fn main() {
    // манифест с comctl32 v6 встраивается линкером: визуальные стили стандартных контролов
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rerun-if-changed=oledoff.manifest");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    // уровень запуска (asInvoker) задан в манифесте явно: свой фрагмент UAC линкера не нужен
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}/oledoff.manifest");

    // иконка: .res собираем сами из oledoff.ico (без rc.exe и зависимостей), link.exe принимает .res
    println!("cargo:rerun-if-changed=oledoff.ico");
    let ico = std::fs::read(format!("{dir}/oledoff.ico")).expect("oledoff.ico");
    let res = ico_to_res(&ico);
    let out = std::env::var("OUT_DIR").unwrap();
    let path = format!("{out}/oledoff.res");
    std::fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={path}");
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

// одна запись .res: заголовок 32 байта (тип и имя — ordinal), данные добиты нулями до 4 байт
fn res_entry(out: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    out.extend([0xFF, 0xFF]);
    out.extend(kind.to_le_bytes());
    out.extend([0xFF, 0xFF]);
    out.extend(name.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // DataVersion
    out.extend(flags.to_le_bytes());
    out.extend(0u16.to_le_bytes()); // LanguageId
    out.extend(0u32.to_le_bytes()); // Version
    out.extend(0u32.to_le_bytes()); // Characteristics
    out.extend(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn ico_to_res(ico: &[u8]) -> Vec<u8> {
    let n = u16_at(ico, 4) as usize;
    let mut out = Vec::new();
    res_entry(&mut out, 0, 0, 0, &[]); // пустая запись-признак формата .res
    let mut group = Vec::new();
    group.extend(0u16.to_le_bytes());
    group.extend(1u16.to_le_bytes());
    group.extend((n as u16).to_le_bytes());
    for i in 0..n {
        let e = 6 + i * 16;
        let size = u32_at(ico, e + 8) as usize;
        let off = u32_at(ico, e + 12) as usize;
        let id = (i + 1) as u16;
        res_entry(&mut out, 3, id, 0x1010, &ico[off..off + size]);
        group.extend([ico[e], ico[e + 1], 0, 0]);
        group.extend(1u16.to_le_bytes()); // planes
        group.extend(32u16.to_le_bytes()); // bitcount
        group.extend((size as u32).to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    res_entry(&mut out, 14, 1, 0x1030, &group);
    out
}
