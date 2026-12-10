use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/mx-control.ico");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }
    let ico = fs::read("assets/mx-control.ico").expect("assets/mx-control.ico mancante");
    let res = build_icon_resource(&ico).expect("Formato assets/mx-control.ico non valido");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR mancante"));
    let res_path = out.join("mx-control-icon.res");
    fs::write(&res_path, res).expect("Scrittura file risorse Windows");
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}

fn build_icon_resource(ico: &[u8]) -> Result<Vec<u8>, &'static str> {
    if ico.len() < 6 {
        return Err("intestazione ICO troppo corta");
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let kind = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || kind != 1 || count == 0 {
        return Err("intestazione ICO non valida");
    }
    let dir_end = 6 + count * 16;
    if ico.len() < dir_end {
        return Err("directory ICO incompleta");
    }

    let mut res = Vec::new();
    // Empty 32-byte header identifying a 32-bit Windows .res file.
    res.extend_from_slice(&[
        0, 0, 0, 0, 0x20, 0, 0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0,
    ]);

    let mut group = Vec::with_capacity(6 + count * 14);
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(count as u16).to_le_bytes());

    for index in 0..count {
        let entry = &ico[6 + index * 16..6 + (index + 1) * 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let end = offset.checked_add(size).ok_or("offset immagine ICO")?;
        if end > ico.len() {
            return Err("dati immagine ICO fuori intervallo");
        }
        let id = (index + 1) as u16;
        // RT_ICON = 3
        push_resource(&mut res, 3, id, &ico[offset..end]);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }

    // RT_GROUP_ICON = 14, ID = 1
    push_resource(&mut res, 14, 1, &group);
    Ok(res)
}

fn push_resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let header_size = 32u32;
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&header_size.to_le_bytes());
    // Numeric TYPE (0xFFFF, kind) and NAME (0xFFFF, id)
    out.extend_from_slice(&0xffffu16.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&0xffffu16.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    // DataVersion (4), MemoryFlags (2: MOVEABLE | PURE = 0x1030), LanguageId (2), Version (4), Characteristics (4)
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0x1030u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}
