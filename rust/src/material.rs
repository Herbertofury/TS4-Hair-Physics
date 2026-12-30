//! Portable, render-only wet-hair policy and per-instance wetness state.
//!
//! No CASP parser, game event subscription, shader hook, portrait cache call,
//! or save mutation is implemented here. Only a separately qualified adapter
//! may supply positive identity/material/source evidence. Unknown cases retain
//! the original material rather than guessing from names, shader families,
//! water appearance, or a selected Sim. No per-update allocation is required.

pub const MAX_WET_CONTACTS: usize = 8;
pub const MAX_PORTRAIT_MATERIALS: usize = 128;
// A caller must provide elapsed *simulation* seconds, not wall-clock gaps.
pub const MAX_ELAPSED_SECONDS: f32 = 3600.0;
const PORTRAIT_LEVELS: u8 = 8;

/// Identity scoped to one lifetime of a rendered actor. The adapter must
/// invalidate the generation on world/actor replacement, not reuse an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WetInstanceId {
    pub session: u64,
    pub actor: u64,
    pub generation: u64,
}

impl WetInstanceId {
    pub fn valid(self) -> bool {
        self.session != 0 && self.actor != 0 && self.generation != 0
    }
}

/// Role of the resolved, exact material, independently established by the
/// adapter. A CASP marked hair does not establish all its material roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialRole {
    HairOnly,
    SkinOnly,
    FusedPaintedHair,
    Other,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialClass {
    HairOnly,
    SkinOnly,
    FusedPaintedHair,
    Other,
    Unverified,
}

/// These fields are assertions from already qualified identity, asset/material
/// and render contracts. The state machine cannot verify game resources itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialEvidence {
    pub role: MaterialRole,
    /// The actual draw/actor/asset identity and source material match.
    pub exact_identity: bool,
    /// The role was established from the resolved asset, not visual guessing.
    pub role_verified: bool,
    /// Positive hair-part semantic (including a separately proven painted-hair role).
    pub trusted_hair_semantic: bool,
    /// Exact stage/layout/material override preserving native alpha/depth/etc.
    pub tint_contract_verified: bool,
    /// An independently qualified mask selects only hair, never the underlying
    /// skin pixels. A texture alpha channel or shared shader is not such proof.
    pub hair_only_mask_verified: bool,
    /// The geometry affected by dynamics is independently identified hair;
    /// never drive fused skin or unknown geometry with wet-hair motion.
    pub isolated_hair_geometry: bool,
}

impl Default for MaterialEvidence {
    fn default() -> Self {
        Self {
            role: MaterialRole::Unverified,
            exact_identity: false,
            role_verified: false,
            trusted_hair_semantic: false,
            tint_contract_verified: false,
            hair_only_mask_verified: false,
            isolated_hair_geometry: false,
        }
    }
}

pub fn classify_material(e: MaterialEvidence) -> MaterialClass {
    if !e.exact_identity || !e.role_verified {
        return MaterialClass::Unverified;
    }
    match e.role {
        MaterialRole::HairOnly if e.trusted_hair_semantic => MaterialClass::HairOnly,
        MaterialRole::FusedPaintedHair if e.trusted_hair_semantic => {
            MaterialClass::FusedPaintedHair
        }
        MaterialRole::SkinOnly => MaterialClass::SkinOnly,
        MaterialRole::Other => MaterialClass::Other,
        _ => MaterialClass::Unverified,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TintApplication {
    /// Leave all native color, alpha, texture, shader and render state alone.
    Original,
    /// Every shaded pixel belongs to independently qualified hair.
    VerifiedHairOnly,
    /// Apply only the independently verified hair mask. The base skin is
    /// unchanged; absent mask/binding proof must use Original instead.
    VerifiedHairMask,
}

/// A decision, not a shader change. Preserve native alpha, skin, and untinted
/// inputs; the multiplier may be used only with the exact stated tint policy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialDecision {
    pub class: MaterialClass,
    pub tint: TintApplication,
    pub rgb_multiplier: f32,
    /// Wet physics is independently qualified; it is allowed to differ from
    /// tint when a hair-only geometry has no safe color contract.
    pub motion_wetness: f32,
    instance: WetInstanceId,
    wetness_snapshot: f32,
    material_revision: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WetnessMode {
    Disabled,
    Auto,
    AlwaysWet,
    AlwaysDry,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WetnessConfig {
    pub seconds_to_wet: f32,
    pub seconds_to_dry: f32,
    /// Fraction of original hair RGB at most removed; preserve original alpha.
    pub max_darkening: f32,
}

impl Default for WetnessConfig {
    fn default() -> Self {
        Self {
            seconds_to_wet: 4.0,
            seconds_to_dry: 120.0,
            max_darkening: 0.18,
        }
    }
}

impl WetnessConfig {
    pub fn valid(self) -> bool {
        self.seconds_to_wet.is_finite()
            && (0.05..=3600.0).contains(&self.seconds_to_wet)
            && self.seconds_to_dry.is_finite()
            && (0.05..=86400.0).contains(&self.seconds_to_dry)
            && self.max_darkening.is_finite()
            && (0.0..=1.0).contains(&self.max_darkening)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WetSource {
    Rain,
    Pool,
    Lake,
    Fountain,
    /// An explicitly qualified gameplay drying action, never inferred from
    /// missing contact events or a rendered pose.
    DryAction,
    Unknown,
}

impl WetSource {
    fn water_contact(self) -> bool {
        matches!(self, Self::Rain | Self::Pool | Self::Lake | Self::Fountain)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContactKey {
    pub source: WetSource,
    /// Exact opaque source identity within this actor/session lifetime. A pool
    /// exit must not remove a different active pool/lake or concurrent rain.
    pub id: u64,
}

impl ContactKey {
    fn valid(self) -> bool {
        self.id != 0 && self.source.water_contact()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WetEventKind {
    ContactBegin,
    ContactEnd,
    /// A qualified discrete splash with absolute wetness floor in [0,1].
    Splash { minimum_wetness: f32 },
    /// Explicit completed drying action. It cannot erase ongoing immersion or rain.
    Dry,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WetEvent {
    pub instance: WetInstanceId,
    pub key: ContactKey,
    /// Strictly increasing positive observation sequence for this whole actor,
    /// assigned by the qualified producer to original events (not replays).
    pub sequence: u64,
    /// Present only after the exact patch-specific event source, actor and
    /// event meaning were proven. "Probably a pool" is not sufficient.
    pub verified: bool,
    pub kind: WetEventKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WetEventResult {
    Applied,
    AlreadyActive,
    NoActiveContact,
    DryBlockedByContact,
    WrongInstance,
    Invalid,
    Stale,
    Unverified,
    UnsupportedSource,
    NeedsResync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WetnessError {
    InvalidIdentity,
    InvalidConfig,
    InvalidElapsed,
    WrongInstance,
    InvalidSnapshot,
    UnverifiedSnapshot,
    Stale,
    InvalidPortraitSummary,
    StalePortraitSummary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PortraitKey {
    material_revision: u64,
    level: u8,
}

/// A request for the adapter to invalidate a portrait; not proof that the
/// game supports or performed invalidation. The adapter owns pending delivery,
/// checks this identity/revision, and must never call guessed game internals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortraitInvalidation {
    pub instance: WetInstanceId,
    pub material_revision: u64,
    /// Discrete wet appearance snapshot; 0 = original/dry.
    pub appearance_level: u8,
}

#[derive(Clone, Debug)]
pub struct WetnessState {
    instance: WetInstanceId,
    config: WetnessConfig,
    mode: WetnessMode,
    auto_wetness: f64,
    weather_drying: bool,
    contacts: [Option<ContactKey>; MAX_WET_CONTACTS],
    last_sequence: u64,
    needs_resync: bool,
    last_portrait: Option<PortraitKey>,
}

impl WetnessState {
    pub fn new(instance: WetInstanceId, config: WetnessConfig) -> Result<Self, WetnessError> {
        if !instance.valid() {
            return Err(WetnessError::InvalidIdentity);
        }
        if !config.valid() {
            return Err(WetnessError::InvalidConfig);
        }
        Ok(Self {
            instance,
            config,
            mode: WetnessMode::Auto,
            auto_wetness: 0.0,
            weather_drying: false,
            contacts: [None; MAX_WET_CONTACTS],
            last_sequence: 0,
            needs_resync: false,
            last_portrait: None,
        })
    }

    pub fn instance(&self) -> WetInstanceId {
        self.instance
    }

    pub fn mode(&self) -> WetnessMode {
        self.mode
    }

    /// Mode overrides appearance and motion independently for this instance.
    /// A caller may continue feeding verified events while forced dry/wet; on
    /// returning to Auto the underlying timeline, not the override, is used.
    pub fn set_mode(&mut self, mode: WetnessMode) {
        self.mode = mode;
    }

    pub fn active_contact_count(&self) -> usize {
        self.contacts.iter().flatten().count()
    }

    pub fn needs_resync(&self) -> bool {
        self.needs_resync
    }

    pub fn last_sequence(&self) -> u64 {
        self.last_sequence
    }

    /// Underlying tracked wetness is unknown after a source-capacity gap.
    pub fn auto_wetness(&self) -> Option<f32> {
        (!self.needs_resync).then_some(self.auto_wetness as f32)
    }

    pub fn effective_wetness(&self) -> f32 {
        match self.mode {
            WetnessMode::Disabled | WetnessMode::AlwaysDry => 0.0,
            WetnessMode::AlwaysWet => 1.0,
            WetnessMode::Auto if self.needs_resync => 0.0, // fail closed: original
            WetnessMode::Auto => self.auto_wetness as f32,
        }
    }

    /// Accept only the exact, qualified event. Ignored/stale/invalid inputs
    /// cannot refresh wetness, dry a Sim, advance the watermark, or remove a
    /// different active source. A verified event that exceeds source capacity
    /// explicitly invalidates automatic coverage until a whole snapshot arrives.
    pub fn observe(&mut self, event: WetEvent) -> WetEventResult {
        if event.instance != self.instance {
            return WetEventResult::WrongInstance;
        }
        if !event.verified {
            return WetEventResult::Unverified;
        }
        if event.sequence == 0 || event.key.id == 0 {
            return WetEventResult::Invalid;
        }
        if event.sequence <= self.last_sequence {
            return WetEventResult::Stale;
        }
        match event.kind {
            WetEventKind::Dry if event.key.source != WetSource::DryAction => {
                return WetEventResult::UnsupportedSource;
            }
            WetEventKind::Dry => {}
            _ if !event.key.valid() => return WetEventResult::UnsupportedSource,
            _ => {}
        }
        if let WetEventKind::Splash { minimum_wetness } = event.kind {
            if !unit_interval(minimum_wetness) {
                return WetEventResult::Invalid;
            }
        }

        self.last_sequence = event.sequence;
        if self.needs_resync {
            return WetEventResult::NeedsResync;
        }
        let existing = self.contacts.iter().position(|slot| *slot == Some(event.key));
        match event.kind {
            WetEventKind::ContactBegin => {
                if existing.is_some() {
                    WetEventResult::AlreadyActive
                } else if let Some(slot) = self.contacts.iter_mut().find(|s| s.is_none()) {
                    *slot = Some(event.key);
                    self.weather_drying = false;
                    WetEventResult::Applied
                } else {
                    self.needs_resync = true;
                    WetEventResult::NeedsResync
                }
            }
            WetEventKind::ContactEnd => {
                if let Some(index) = existing {
                    self.contacts[index] = None;
                    WetEventResult::Applied
                } else {
                    WetEventResult::NoActiveContact
                }
            }
            WetEventKind::Splash { minimum_wetness } => {
                self.auto_wetness = self.auto_wetness.max(f64::from(minimum_wetness));
                WetEventResult::Applied
            }
            WetEventKind::Dry => {
                // Verified shelter keeps the rain contact identity for later
                // re-exposure, but is not wetting the hair. Immersion still wins.
                if self.contacts.iter().flatten().any(|c| c.source != WetSource::Rain || !self.weather_drying) {
                    WetEventResult::DryBlockedByContact
                } else {
                    self.auto_wetness = 0.0;
                    WetEventResult::Applied
                }
            }
        }
    }

    /// Recovery requires a complete positive observation, not a timeout or
    /// guesses about unknown sources. The adapter must verify every contact and
    /// that the wetness value is authoritative for the same actor/generation.
    /// Invalid snapshots are transactional; all previous state is unchanged.
    pub fn reconcile(
        &mut self,
        instance: WetInstanceId,
        sequence: u64,
        verified_complete: bool,
        contacts: &[ContactKey],
        wetness: f32,
    ) -> Result<(), WetnessError> {
        if instance != self.instance {
            return Err(WetnessError::WrongInstance);
        }
        if !verified_complete {
            return Err(WetnessError::UnverifiedSnapshot);
        }
        if sequence == 0 || sequence <= self.last_sequence {
            return Err(WetnessError::Stale);
        }
        if contacts.len() > MAX_WET_CONTACTS || !unit_interval(wetness) {
            return Err(WetnessError::InvalidSnapshot);
        }
        let mut next = [None; MAX_WET_CONTACTS];
        for (i, &key) in contacts.iter().enumerate() {
            if !key.valid() || contacts[..i].contains(&key) {
                return Err(WetnessError::InvalidSnapshot);
            }
            next[i] = Some(key);
        }
        self.contacts = next;
        self.weather_drying = false;
        self.auto_wetness = f64::from(wetness);
        self.last_sequence = sequence;
        self.needs_resync = false;
        Ok(())
    }

    /// Analytic, bounded progress based on validated simulation seconds. There
    /// is no per-frame integration loop, wall-clock timer, or background worker.
    /// Paused simulation passes zero; actual discontinuities are handled by the
    /// caller using a fresh identity or a complete qualified snapshot.
    pub fn advance(&mut self, elapsed_seconds: f32) -> Result<(), WetnessError> {
        if !elapsed_seconds.is_finite() || !(0.0..=MAX_ELAPSED_SECONDS).contains(&elapsed_seconds) {
            return Err(WetnessError::InvalidElapsed);
        }
        if self.needs_resync || elapsed_seconds == 0.0 {
            return Ok(());
        }
        // Use f64 intermediate math and clamp once. Impossible elapsed values
        // were rejected above. No frame hitch or accumulated iteration count.
        self.weather_drying = false;
        let amount = if self.active_contact_count() > 0 {
            f64::from(elapsed_seconds) / f64::from(self.config.seconds_to_wet)
        } else {
            -f64::from(elapsed_seconds) / f64::from(self.config.seconds_to_dry)
        };
        self.auto_wetness = (self.auto_wetness + amount).clamp(0.0, 1.0);
        Ok(())
    }

    /// Optional progressive scalp-to-tip drying for an already verified
    /// normalized strand coordinate. Never infer this from texture Y. Roots
    /// reach dry first; the tip follows the global timer. Uniform when wetting
    /// or under an explicit override. This is a policy value, not a shader.
    pub fn strand_wetness(&self, scalp_to_tip: f32) -> Option<f32> {
        if !unit_interval(scalp_to_tip) {
            return None;
        }
        let wetness = self.effective_wetness();
        if self.mode == WetnessMode::Auto && !self.needs_resync && (self.active_contact_count() == 0 || self.weather_drying) {
            let root = wetness * wetness;
            Some((root + (wetness - root) * scalp_to_tip).clamp(0.0, 1.0))
        } else {
            Some(wetness)
        }
    }

    pub fn material_decision(&self, evidence: MaterialEvidence) -> MaterialDecision {
        let class = classify_material(evidence);
        let wetness = self.effective_wetness();
        let mut tint = TintApplication::Original;
        let mut rgb_multiplier = 1.0;
        let hair_role = matches!(class, MaterialClass::HairOnly | MaterialClass::FusedPaintedHair);
        let motion_wetness = if hair_role && evidence.isolated_hair_geometry {
            wetness
        } else {
            0.0
        };
        if wetness > 0.0 && evidence.tint_contract_verified {
            let candidate = 1.0 - self.config.max_darkening * wetness;
            if candidate < 1.0 {
                match class {
                    MaterialClass::HairOnly => tint = TintApplication::VerifiedHairOnly,
                    MaterialClass::FusedPaintedHair if evidence.hair_only_mask_verified => {
                        tint = TintApplication::VerifiedHairMask;
                    }
                    _ => {}
                }
                if tint != TintApplication::Original {
                    rgb_multiplier = candidate;
                }
            }
        }
        MaterialDecision {
            class,
            tint,
            rgb_multiplier,
            motion_wetness,
            instance: self.instance,
            wetness_snapshot: wetness,
            material_revision: None,
        }
    }

    /// Bind a decision to the complete material-representation revision.
    /// Unbound decisions can be evaluated by offline callers but cannot be
    /// submitted as current portrait evidence.
    pub fn material_decision_at_revision(
        &self,
        material_revision: u64,
        evidence: MaterialEvidence,
    ) -> Result<MaterialDecision, WetnessError> {
        if material_revision == 0 {
            return Err(WetnessError::InvalidPortraitSummary);
        }
        let mut decision = self.material_decision(evidence);
        decision.material_revision = Some(material_revision);
        Ok(decision)
    }

    /// Aggregate decisions for the **complete hair representation** once per
    /// actor/material revision, NOT per draw/material/pass. The adapter must
    /// increase material_revision on any appearance/qualification/asset change.
    /// Use material_decision_at_revision to bind each decision to the exact
    /// revision. Empty complete decisions means no hair. Stale/incomplete/unqualified
    /// aggregate observations are not accepted as current portrait evidence.
    ///
    /// Portrait snapshots use eight wet-appearance buckets to avoid cache
    /// invalidation every physics frame; actual rendered wetness is continuous.
    /// Emit only when a visible tint bucket changes, or the material revision
    /// changes while either previous/current appearance is tinted. No initial
    /// dry request, no motion-only refresh, and no claim of native delivery.
    pub fn portrait_request(
        &mut self,
        material_revision: u64,
        complete: bool,
        decisions: &[MaterialDecision],
    ) -> Result<Option<PortraitInvalidation>, WetnessError> {
        if !complete || material_revision == 0 || decisions.len() > MAX_PORTRAIT_MATERIALS {
            return Err(WetnessError::InvalidPortraitSummary);
        }
        if self.last_portrait.is_some_and(|old| material_revision < old.material_revision) {
            return Err(WetnessError::StalePortraitSummary);
        }
        let wetness = self.effective_wetness();
        if decisions.iter().any(|d| {
            d.instance != self.instance
                || d.material_revision != Some(material_revision)
                || d.wetness_snapshot.to_bits() != wetness.to_bits()
        }) {
            return Err(WetnessError::StalePortraitSummary);
        }
        let has_tint = decisions.iter().any(|d| d.tint != TintApplication::Original);
        let level = if has_tint {
            (wetness * f32::from(PORTRAIT_LEVELS)).ceil() as u8
        } else {
            0
        };
        let current = PortraitKey { material_revision, level };
        let changed = match self.last_portrait {
            Some(last) => {
                last.level != current.level
                    || (last.material_revision != current.material_revision
                        && (last.level != 0 || current.level != 0))
            }
            None => current.level != 0,
        };
        self.last_portrait = Some(current);
        Ok(changed.then_some(PortraitInvalidation {
            instance: self.instance,
            material_revision,
            appearance_level: level,
        }))
    }
}

fn unit_interval(value: f32) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// Wetting rate for a verified interval of the simulation clock. Contacts
/// already exclude dry pool edges, nearby fountains and unrelated actors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherExposure {
    Sheltered,
    Rain,
    HeavyRain,
}

impl WetnessState {
    /// Use in place of advance when the game provides exact exposure and
    /// elapsed Sim minutes. A weather change splits the interval at its event.
    /// Contact identities dominate weather; a roof cannot block immersion.
    pub fn advance_weather(
        &mut self,
        instance: WetInstanceId,
        sequence: u64,
        elapsed_sim_minutes: f64,
        weather: WeatherExposure,
    ) -> Result<(), WetnessError> {
        if instance != self.instance { return Err(WetnessError::WrongInstance); }
        if sequence == 0 || sequence <= self.last_sequence { return Err(WetnessError::Stale); }
        if self.needs_resync { return Err(WetnessError::UnverifiedSnapshot); }
        if !(0.0..=120.0).contains(&elapsed_sim_minutes) {
            return Err(WetnessError::InvalidElapsed);
        }
        let contacts = self.contacts.iter().flatten();
        let immersed = contacts.clone().any(|c| c.source != WetSource::Rain);
        let has_rain = contacts.clone().any(|c| c.source == WetSource::Rain);
        if !has_rain && weather != WeatherExposure::Sheltered {
            return Err(WetnessError::UnverifiedSnapshot);
        }
        let minutes = if immersed { 2.0 } else {
            match weather {
                WeatherExposure::HeavyRain => 8.0,
                WeatherExposure::Rain => 60.0,
                WeatherExposure::Sheltered => -45.0,
            }
        };
        self.weather_drying = !immersed && weather == WeatherExposure::Sheltered;
        self.auto_wetness = (self.auto_wetness + elapsed_sim_minutes / minutes).clamp(0.,1.);
        self.last_sequence = sequence;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(actor: u64) -> WetInstanceId {
        WetInstanceId { session: 1, actor, generation: 1 }
    }

    #[test]
    fn verified_exposure_preserves_clock_and_umbrella_semantics() {
        use WeatherExposure::*;
        let mut a=state(1);
        assert!(a.advance_weather(id(1),1,1.,Rain).is_err());
        a.observe(event(1,1,WetSource::Rain,1,WetEventKind::ContactBegin));
        a.advance_weather(id(1),2,15.,Rain).unwrap();
        assert_eq!(a.effective_wetness(),0.25);
        a.advance_weather(id(1),3,2.,HeavyRain).unwrap();
        assert_eq!(a.effective_wetness(),0.5);
        a.advance_weather(id(1),4,0.,HeavyRain).unwrap();
        assert_eq!(a.effective_wetness(),0.5);
        a.advance_weather(id(1),5,11.25,Sheltered).unwrap();
        assert_eq!(a.effective_wetness(),0.25);
        assert!(a.strand_wetness(0.) < a.strand_wetness(1.));
        a.observe(event(1,6,WetSource::Pool,2,WetEventKind::ContactBegin));
        a.advance_weather(id(1),7,1.,Sheltered).unwrap();
        assert_eq!(a.effective_wetness(),0.75);
        assert!(a.advance_weather(id(2),8,1.,Rain).is_err());
        assert!(a.advance_weather(id(1),7,1.,Rain).is_err());
        assert!(a.advance_weather(id(1),8,f64::NAN,Rain).is_err());
        assert_eq!(a.effective_wetness(),0.75);
    }

    #[test]
    fn dry_action_respects_verified_shelter_but_not_immersion() {
        let mut a=state(1);
        let dry=|seq| event(1,seq,WetSource::DryAction,99,WetEventKind::Dry);
        a.observe(event(1,1,WetSource::Rain,1,WetEventKind::ContactBegin));
        a.advance_weather(id(1),2,4.,WeatherExposure::HeavyRain).unwrap();
        assert_eq!(a.observe(dry(3)),WetEventResult::DryBlockedByContact);
        a.advance_weather(id(1),4,0.,WeatherExposure::Sheltered).unwrap();
        assert_eq!(a.observe(dry(5)),WetEventResult::Applied);
        assert_eq!(a.effective_wetness(),0.);
        assert_eq!(a.active_contact_count(),1);
        a.observe(event(1,6,WetSource::Pool,2,WetEventKind::ContactBegin));
        a.advance_weather(id(1),7,1.,WeatherExposure::Sheltered).unwrap();
        assert_eq!(a.observe(dry(8)),WetEventResult::DryBlockedByContact);
        assert_eq!(a.effective_wetness(),0.5);
        a.observe(event(1,9,WetSource::Pool,2,WetEventKind::ContactEnd));
        a.advance_weather(id(1),10,0.,WeatherExposure::Sheltered).unwrap();
        assert_eq!(a.observe(dry(11)),WetEventResult::Applied);
        assert_eq!(a.effective_wetness(),0.);
        a.advance_weather(id(1),12,1.,WeatherExposure::HeavyRain).unwrap();
        assert_eq!(a.effective_wetness(),0.125);
    }

    fn state(actor: u64) -> WetnessState {
        WetnessState::new(id(actor), WetnessConfig::default()).unwrap()
    }

    fn evidence(role: MaterialRole) -> MaterialEvidence {
        MaterialEvidence {
            role,
            exact_identity: true,
            role_verified: true,
            trusted_hair_semantic: true,
            tint_contract_verified: true,
            hair_only_mask_verified: false,
            isolated_hair_geometry: true,
        }
    }

    fn event(actor: u64, sequence: u64, source: WetSource, source_id: u64, kind: WetEventKind) -> WetEvent {
        WetEvent {
            instance: id(actor),
            key: ContactKey { source, id: source_id },
            sequence,
            verified: true,
            kind,
        }
    }

    #[test]
    fn wet_painted_scalp_never_tints_skin_without_proven_exclusive_mask() {
        let mut wet = state(1);
        wet.set_mode(WetnessMode::AlwaysWet);
        let hair = wet.material_decision(evidence(MaterialRole::HairOnly));
        assert_eq!(hair.tint, TintApplication::VerifiedHairOnly);
        assert!(hair.rgb_multiplier < 1.0);
        let mut fused = evidence(MaterialRole::FusedPaintedHair);
        fused.isolated_hair_geometry = false;
        let safe = wet.material_decision(fused);
        assert_eq!(safe.class, MaterialClass::FusedPaintedHair);
        assert_eq!(safe.tint, TintApplication::Original);
        assert_eq!(safe.rgb_multiplier, 1.0);
        assert_eq!(safe.motion_wetness, 0.0);
        fused.hair_only_mask_verified = true;
        let masked = wet.material_decision(fused);
        assert_eq!(masked.tint, TintApplication::VerifiedHairMask);
        assert_eq!(masked.motion_wetness, 0.0);
        fused.tint_contract_verified = false;
        assert_eq!(wet.material_decision(fused).tint, TintApplication::Original);

        for role in [MaterialRole::SkinOnly, MaterialRole::Other, MaterialRole::Unverified] {
            let untouched = wet.material_decision(evidence(role));
            assert_eq!(untouched.tint, TintApplication::Original);
            assert_eq!(untouched.rgb_multiplier, 1.0);
            assert_eq!(untouched.motion_wetness, 0.0);
        }
        let mut guessed = evidence(MaterialRole::HairOnly);
        guessed.exact_identity = false;
        assert_eq!(wet.material_decision(guessed).class, MaterialClass::Unverified);
        guessed.exact_identity = true;
        guessed.role_verified = false;
        assert_eq!(wet.material_decision(guessed).motion_wetness, 0.0);
        guessed.role_verified = true;
        guessed.trusted_hair_semantic = false;
        assert_eq!(wet.material_decision(guessed).tint, TintApplication::Original);
    }

    #[test]
    fn independent_instances_and_overrides_preserve_auto_timeline() {
        let mut a = state(1);
        let mut b = state(2);
        let rain = event(1, 1, WetSource::Rain, 10, WetEventKind::ContactBegin);
        assert_eq!(a.observe(rain), WetEventResult::Applied);
        assert_eq!(b.observe(rain), WetEventResult::WrongInstance);
        a.advance(2.0).unwrap();
        assert_eq!(a.effective_wetness(), 0.5);
        assert_eq!(b.effective_wetness(), 0.0);
        a.set_mode(WetnessMode::AlwaysDry);
        assert_eq!(a.effective_wetness(), 0.0);
        a.advance(1.0).unwrap();
        a.set_mode(WetnessMode::AlwaysWet);
        assert_eq!(a.effective_wetness(), 1.0);
        a.set_mode(WetnessMode::Auto);
        assert_eq!(a.effective_wetness(), 0.75);
        let mut new_generation = rain;
        new_generation.instance.generation += 1;
        new_generation.sequence += 1;
        assert_eq!(a.observe(new_generation), WetEventResult::WrongInstance);
        a.set_mode(WetnessMode::Disabled);
        let d = a.material_decision(evidence(MaterialRole::HairOnly));
        assert_eq!(d.rgb_multiplier, 1.0);
        assert_eq!(d.motion_wetness, 0.0);
        assert_eq!(b.last_sequence(), 0);
    }

    #[test]
    fn unknown_or_unverified_lake_and_fountain_events_do_not_guess() {
        let mut s = state(1);
        let mut lake = event(1, 100, WetSource::Lake, 101, WetEventKind::ContactBegin);
        lake.verified = false;
        assert_eq!(s.observe(lake), WetEventResult::Unverified);
        let mut fountain = event(1, 101, WetSource::Fountain, 102, WetEventKind::Splash { minimum_wetness: 1.0 });
        fountain.verified = false;
        assert_eq!(s.observe(fountain), WetEventResult::Unverified);
        let unknown = event(1, 102, WetSource::Unknown, 103, WetEventKind::ContactBegin);
        assert_eq!(s.observe(unknown), WetEventResult::UnsupportedSource);
        assert_eq!(s.last_sequence(), 0);
        s.advance(4.0).unwrap();
        assert_eq!(s.effective_wetness(), 0.0);
        // Only a genuinely qualified source can activate those event kinds.
        lake.sequence = 1;
        lake.verified = true;
        assert_eq!(s.observe(lake), WetEventResult::Applied);
        s.advance(4.0).unwrap();
        assert_eq!(s.effective_wetness(), 1.0);
        assert_eq!(s.observe(event(1, 2, WetSource::Lake, 101, WetEventKind::ContactEnd)), WetEventResult::Applied);
        s.advance(120.0).unwrap();
        fountain.sequence = 3;
        fountain.verified = true;
        assert_eq!(s.observe(fountain), WetEventResult::Applied);
        assert_eq!(s.effective_wetness(), 1.0);
        assert_eq!(s.active_contact_count(), 0);
    }

    #[test]
    fn exact_sources_overlap_end_dry_and_replay_are_separate() {
        let mut s = state(1);
        let rain = event(1, 1, WetSource::Rain, 11, WetEventKind::ContactBegin);
        let pool = event(1, 2, WetSource::Pool, 22, WetEventKind::ContactBegin);
        assert_eq!(s.observe(rain), WetEventResult::Applied);
        assert_eq!(s.observe(pool), WetEventResult::Applied);
        assert_eq!(s.observe(rain), WetEventResult::Stale);
        s.advance(4.0).unwrap();
        assert_eq!(s.effective_wetness(), 1.0);
        assert_eq!(s.observe(event(1, 3, WetSource::Pool, 33, WetEventKind::ContactEnd)), WetEventResult::NoActiveContact);
        assert_eq!(s.active_contact_count(), 2);
        assert_eq!(s.observe(event(1, 4, WetSource::Rain, 11, WetEventKind::ContactEnd)), WetEventResult::Applied);
        assert_eq!(s.active_contact_count(), 1);
        assert_eq!(s.observe(event(1, 5, WetSource::DryAction, 55, WetEventKind::Dry)), WetEventResult::DryBlockedByContact);
        s.advance(10.0).unwrap();
        assert_eq!(s.effective_wetness(), 1.0);
        assert_eq!(s.observe(event(1, 6, WetSource::Pool, 22, WetEventKind::ContactEnd)), WetEventResult::Applied);
        s.advance(60.0).unwrap();
        assert_eq!(s.effective_wetness(), 0.5);
        assert_eq!(s.strand_wetness(0.0), Some(0.25));
        assert_eq!(s.strand_wetness(1.0), Some(0.5));
        assert_eq!(s.strand_wetness(f32::NAN), None);
        assert_eq!(s.observe(event(1, 7, WetSource::DryAction, 55, WetEventKind::Dry)), WetEventResult::Applied);
        assert_eq!(s.effective_wetness(), 0.0);
        assert_eq!(s.observe(pool), WetEventResult::Stale);
    }

    #[test]
    fn portrait_change_only_aggregate_and_stale_protection() {
        let mut s = state(1);
        let hair = evidence(MaterialRole::HairOnly);
        let skin = evidence(MaterialRole::SkinOnly);
        let dry = [s.material_decision_at_revision(1, hair).unwrap(), s.material_decision_at_revision(1, skin).unwrap()];
        assert_eq!(s.portrait_request(1, true, &dry).unwrap(), None);
        s.observe(event(1, 1, WetSource::Fountain, 10, WetEventKind::Splash { minimum_wetness: 1.0 }));
        assert_eq!(s.portrait_request(1, true, &dry), Err(WetnessError::StalePortraitSummary));
        let wet = [s.material_decision_at_revision(1, hair).unwrap(), s.material_decision_at_revision(1, skin).unwrap()];
        let first = s.portrait_request(1, true, &wet).unwrap().unwrap();
        assert_eq!(first.instance, id(1));
        assert_eq!(first.appearance_level, PORTRAIT_LEVELS);
        assert_eq!(s.portrait_request(1, true, &wet).unwrap(), None);
        assert_eq!(s.portrait_request(1, false, &wet), Err(WetnessError::InvalidPortraitSummary));
        let mut other = state(2);
        other.set_mode(WetnessMode::AlwaysWet);
        assert_eq!(s.portrait_request(1, true, &[other.material_decision_at_revision(1, hair).unwrap()]), Err(WetnessError::StalePortraitSummary));
        s.advance(1.0).unwrap();
        let damp = [s.material_decision_at_revision(1, hair).unwrap(), s.material_decision_at_revision(1, skin).unwrap()];
        assert_eq!(s.portrait_request(1, true, &damp).unwrap(), None);
        s.advance(59.0).unwrap();
        let damp = [s.material_decision_at_revision(1, hair).unwrap(), s.material_decision_at_revision(1, skin).unwrap()];
        assert_eq!(s.portrait_request(1, true, &damp).unwrap().unwrap().appearance_level, 4);
        assert_eq!(s.portrait_request(1, true, &damp).unwrap(), None);
        assert_eq!(s.portrait_request(2, true, &damp), Err(WetnessError::StalePortraitSummary));
        let revised = [s.material_decision_at_revision(2, hair).unwrap(), s.material_decision_at_revision(2, skin).unwrap()];
        assert!(s.portrait_request(2, true, &revised).unwrap().is_some());
        assert_eq!(s.portrait_request(1, true, &damp), Err(WetnessError::StalePortraitSummary));

        // The hairstyle changed to fused painted hair with no verified mask:
        // clear the old tinted portrait once, never repeat for motion-only.
        let fused = [s.material_decision_at_revision(3, evidence(MaterialRole::FusedPaintedHair)).unwrap()];
        assert_eq!(s.portrait_request(3, true, &fused).unwrap().unwrap().appearance_level, 0);
        assert_eq!(s.portrait_request(3, true, &fused).unwrap(), None);
        s.set_mode(WetnessMode::Disabled);
        let dry = [s.material_decision_at_revision(4, hair).unwrap()];
        assert_eq!(s.portrait_request(4, true, &dry).unwrap(), None);
    }

    #[test]
    fn portrait_forced_wet_to_dry_immediately_invalidates_once() {
        let mut s = state(1);
        let hair = evidence(MaterialRole::HairOnly);
        s.set_mode(WetnessMode::AlwaysWet);
        let wet = [s.material_decision_at_revision(7, hair).unwrap()];
        let first = s.portrait_request(7, true, &wet).unwrap().unwrap();
        assert_eq!(first.appearance_level, PORTRAIT_LEVELS);
        s.set_mode(WetnessMode::AlwaysDry);
        let dry = [s.material_decision_at_revision(7, hair).unwrap()];
        assert_eq!(s.portrait_request(7, true, &dry).unwrap().unwrap().appearance_level, 0);
        assert_eq!(s.portrait_request(7, true, &dry).unwrap(), None);
        assert_eq!(s.portrait_request(7, true, &wet), Err(WetnessError::StalePortraitSummary));
        assert_eq!(s.portrait_request(7, true, &[s.material_decision(hair)]), Err(WetnessError::StalePortraitSummary));
    }

    #[test]
    fn bounded_drying_is_consistent_across_frame_partitions() {
        let mut a = state(1);
        let mut b = state(2);
        for (actor, s) in [(1, &mut a), (2, &mut b)] {
            assert_eq!(s.observe(event(actor, 1, WetSource::Pool, 1,
                WetEventKind::Splash { minimum_wetness: 1.0 })), WetEventResult::Applied);
        }
        a.advance(120.0).unwrap();
        for _ in 0..14_400 {
            b.advance(1.0 / 120.0).unwrap();
        }
        assert_eq!(a.effective_wetness(), 0.0);
        assert!(b.effective_wetness() <= 1e-6);
        assert_eq!(b.material_decision(evidence(MaterialRole::HairOnly)).rgb_multiplier, 1.0);
    }

    #[test]
    fn bounds_nonfinite_and_complete_reconciliation_fail_closed() {
        assert!(WetnessState::new(id(0), WetnessConfig::default()).is_err());
        let config = WetnessConfig { seconds_to_dry: f32::NAN, ..WetnessConfig::default() };
        assert!(WetnessState::new(id(1), config).is_err());
        let config = WetnessConfig { max_darkening: 2.0, ..WetnessConfig::default() };
        assert!(WetnessState::new(id(1), config).is_err());
        let mut s = state(1);
        assert_eq!(s.observe(event(1, 1, WetSource::Pool, 2, WetEventKind::Splash { minimum_wetness: f32::INFINITY })), WetEventResult::Invalid);
        assert_eq!(s.last_sequence(), 0);
        for i in 1..=MAX_WET_CONTACTS as u64 {
            assert_eq!(s.observe(event(1, i, WetSource::Pool, i, WetEventKind::ContactBegin)), WetEventResult::Applied);
        }
        s.advance(4.0).unwrap();
        let active = s.active_contact_count();
        for bad in [-1.0, f32::NAN, f32::INFINITY, MAX_ELAPSED_SECONDS + 1.0] {
            assert_eq!(s.advance(bad), Err(WetnessError::InvalidElapsed));
        }
        s.advance(0.0).unwrap();
        assert_eq!(s.effective_wetness(), 1.0);
        let next = MAX_WET_CONTACTS as u64 + 1;
        assert_eq!(s.observe(event(1, next, WetSource::Rain, 99, WetEventKind::ContactBegin)), WetEventResult::NeedsResync);
        assert_eq!(s.active_contact_count(), active);
        assert!(s.needs_resync());
        assert_eq!(s.auto_wetness(), None);
        assert_eq!(s.effective_wetness(), 0.0);
        assert_eq!(s.reconcile(id(1), next + 1, false, &[], 1.0), Err(WetnessError::UnverifiedSnapshot));
        let key = ContactKey { source: WetSource::Rain, id: 99 };
        assert_eq!(s.reconcile(id(1), next + 1, true, &[key, key], 1.0), Err(WetnessError::InvalidSnapshot));
        assert_eq!(s.reconcile(id(1), next + 1, true, &[key], f32::NAN), Err(WetnessError::InvalidSnapshot));
        s.reconcile(id(1), next + 1, true, &[key], 0.8).unwrap();
        assert!(!s.needs_resync());
        assert_eq!(s.active_contact_count(), 1);
        assert_eq!(s.effective_wetness(), 0.8);
        assert_eq!(s.observe(event(1, next + 2, WetSource::Rain, 99, WetEventKind::ContactEnd)), WetEventResult::Applied);
        s.advance(MAX_ELAPSED_SECONDS).unwrap();
        assert_eq!(s.effective_wetness(), 0.0);
    }
}
