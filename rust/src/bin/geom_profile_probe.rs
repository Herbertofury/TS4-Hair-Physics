//! Diagnostic-only framed read of independently identified original GEOM resources.
//! Never writes asset data, performs native injection, or claims active rig proof.
use std::{collections::BTreeMap, io::{self, BufWriter, Read, Write}};
use ts4_hair_physics::{classifier::Config, profile::{decode_casp, decode_geom, decode_rig, BoneRole}};

/// Framed, read-only CASP/RIG compatibility checks. Feed all candidate
/// rigs before GEOMs. Multiple matches must never select an active rig.
fn associations() -> Result<(), Box<dyn std::error::Error>> {
    let mut input = io::stdin().lock();
    let mut out = BufWriter::new(io::stdout().lock());
    let mut rigs = Vec::new();
    let mut total = 0usize;
    loop {
        let mut header = [0u8; 8];
        if input.read(&mut header[..1])? == 0 { break; }
        input.read_exact(&mut header[1..])?;
        let size = u32::from_le_bytes(header[4..].try_into()?) as usize;
        if size == 0 || size > 128 * 1024 * 1024 { return Err("invalid fixture size".into()); }
        let mut data = vec![0; size];
        input.read_exact(&mut data)?;
        match &header[..4] {
            b"CASP" => {
                let part = decode_casp(&data).map_err(|e| format!("CASP: {e:?}"))?;
                let keys = part.lods.iter().flat_map(|(level, meshes)| meshes.iter().map(move |k| (level,k)))
                    .map(|(level,k)| format!(r#"[{},"{:08X}:{:08X}:{:016X}",{}]"#,level,k.kind,k.group,k.instance,part.links_hair(*level,*k)))
                    .collect::<Vec<_>>().join(",");
                writeln!(out,r#"{{"version":{},"body_type":{},"age_gender":{},"species":{},"links":[{}]}}"#,part.version,part.body_type,part.age_gender,part.species,keys)?;
            }
            b"RIG " => {
                total += size;
                if total > 32 * 1024 * 1024 || rigs.len() >= 4096 { return Err("rig limits exceeded".into()); }
                let rig = decode_rig(&data).map_err(|e| format!("RIG: {e:?}"))?;
                let hashes = rig.roles().iter().map(|b|format!(r#""{:08X}""#,b.hash)).collect::<Vec<_>>().join(",");
                let heads = rig.roles().iter().filter(|b| b.role == BoneRole::Scalp).count();
                writeln!(out,r#"{{"hashes":[{}],"heads":{}}}"#,hashes,heads)?;
                rigs.push(rig);
            }
            b"GEOM" | b"G044" => {
                let geom = match ts4_hair_physics::profile::decode_geom_resource(&data,&Config::default()) {
                    Ok(geom) => geom,
                    Err(e) => { writeln!(out,r#"{{"rejected":"{e:?}"}}"#)?; out.flush()?; continue; }
                };
                let matches = rigs.iter().enumerate().filter(|(_,r)| r.bind_palette(&geom).is_ok())
                    .map(|(i,_)| i.to_string()).collect::<Vec<_>>().join(",");
                writeln!(out,r#"{{"compatible_rigs":[{}],"version":{},"vertices":{},"triangles":{},"live_rig_verified":false}}"#,matches,geom.version,geom.positions.len(),geom.triangles.len())?;
            }
            _ => return Err("invalid resource frame".into()),
        }
        out.flush()?;
    }
    Ok(())
}
#[path="geom_profile_probe/style.rs"]
mod style;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().skip(1).collect::<Vec<_>>() == ["--style-fixture-stdin"] { return style::run(); }
    if std::env::args().skip(1).collect::<Vec<_>>() == ["--association-fixture-stdin"] { return associations(); }
    if std::env::args().skip(1).collect::<Vec<_>>() != ["--historical-verified-fixture-stdin"] { return Err("requires authenticated historical fixture input".into()); }
    let mut input=io::stdin().lock(); let mut out=BufWriter::new(io::stdout().lock());
    loop {
        let mut head=[0u8;8]; if input.read(&mut head[..1])?==0 {break;} input.read_exact(&mut head[1..])?;
        let offset=u32::from_le_bytes(head[..4].try_into()?) as usize; let size=u32::from_le_bytes(head[4..].try_into()?) as usize;
        if !matches!(offset,0|44) || size==0 || size>128*1024*1024 {return Err("invalid fixture frame".into());}
        let mut payload=vec![0;size]; input.read_exact(&mut payload)?;
        let g=decode_geom(&payload,offset,offset==44,&Config::default()).map_err(|e|format!("GEOM rejected: {e:?}"))?;
        let mut weights=BTreeMap::<u8,u64>::new();
        for row in &g.skin {for (&index,&weight) in row.palette_indices.iter().zip(&row.weights) {if weight>0.0{*weights.entry(index).or_default()+=1;}}}
        let palette=g.palette_hashes.iter().map(|h|format!("\"{h:08X}\"")).collect::<Vec<_>>().join(",");
        let weights=weights.iter().map(|(k,v)|format!("\"{k}\":{v}")).collect::<Vec<_>>().join(",");
        writeln!(out,"{{\"version\":{},\"vertices\":{},\"triangles\":{},\"skin_vertices\":{},\"palette_hashes\":[{}],\"weighted_palette_entries\":{{{}}},\"runtime_claim\":false}}",g.version,g.positions.len(),g.triangles.len(),g.skin.len(),palette,weights)?;
        // Exact canonical records follow the metadata, with lengths derivable
        // from those validated counts; the Python fixture compares every byte.
        for row in &g.positions {for v in row {out.write_all(&v.to_le_bytes())?;}}
        for row in &g.triangles {for v in row {out.write_all(&v.to_le_bytes())?;}}
        for row in &g.skin {out.write_all(&row.palette_indices)?;for w in row.weights {out.write_all(&w.to_le_bytes())?;}}
        out.flush()?;
    } Ok(())
}
