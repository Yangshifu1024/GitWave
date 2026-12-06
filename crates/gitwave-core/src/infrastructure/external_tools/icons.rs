//! Icons for the terminal and editor the toolbar remembers.
//!
//! Each platform stores the application's own icon next to its install: a
//! macOS bundle's `.icns`, a Windows executable's icon resource, or a Linux
//! desktop file's `Icon`. A missing or unreadable icon is `None`, and the
//! toolbar draws its generic mark instead.

use std::path::Path;
#[cfg(any(test, unix))]
use std::path::PathBuf;

const MAX_EDGE: u32 = 64;
const MAX_READ: usize = 2 * 1024 * 1024;

/// Pixels or SVG markup for one application icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolIcon {
    Rgba {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    },
    Svg(String),
}

/// Icon for a discovered terminal id, when the platform can read one.
pub fn terminal_icon(id: &str) -> Option<ToolIcon> {
    if id.is_empty() || id.len() > 256 {
        return None;
    }
    #[cfg(target_os = "macos")]
    return super::terminals::executable_for(id).and_then(|path| macos_icon(&path));
    #[cfg(windows)]
    return super::terminals::executable_for(id).and_then(|path| windows_icon(&path));
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let names = super::terminals::icon_names(id);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        linux_icon(&refs)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = id;
        None
    }
}

/// Icon for a supported editor id, when the platform can read one.
pub fn editor_icon(id: &str) -> Option<ToolIcon> {
    if id.is_empty() || id.len() > 64 {
        return None;
    }
    #[cfg(target_os = "macos")]
    return super::editor_install_path(id).and_then(|path| macos_icon(&path));
    #[cfg(windows)]
    return super::editor_install_path(id).and_then(|path| windows_icon(&path));
    #[cfg(all(unix, not(target_os = "macos")))]
    return linux_icon(editor_icon_names(id));
    #[cfg(not(any(unix, windows)))]
    {
        let _ = id;
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn editor_icon_names(id: &str) -> &'static [&'static str] {
    match id {
        "vscode" => &[
            "code",
            "code-oss",
            "visual-studio-code",
            "com.visualstudio.code",
        ],
        "zed" => &["dev.zed.Zed", "zed"],
        "vscodium" => &["codium", "com.vscodium.codium", "vscodium"],
        _ => &[],
    }
}

#[cfg(any(test, unix))]
fn read_limited(path: &Path, max: usize) -> Option<Vec<u8>> {
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() as usize > max {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    (bytes.len() <= max).then_some(bytes)
}

fn raster_icon(bytes: &[u8]) -> Option<ToolIcon> {
    if bytes.len() > MAX_READ {
        return None;
    }
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 || width > 1024 || height > 1024 {
        return None;
    }
    let (width, height, pixels) = downscale(image, MAX_EDGE);
    Some(ToolIcon::Rgba {
        width,
        height,
        pixels,
    })
}

fn downscale(image: image::RgbaImage, max_edge: u32) -> (u32, u32, Vec<u8>) {
    let (width, height) = image.dimensions();
    if width <= max_edge && height <= max_edge {
        return (width, height, image.into_raw());
    }
    let longest = width.max(height);
    let target_w = ((u64::from(width) * u64::from(max_edge)) / u64::from(longest)).max(1) as u32;
    let target_h = ((u64::from(height) * u64::from(max_edge)) / u64::from(longest)).max(1) as u32;
    let mut pixels = vec![0u8; target_w as usize * target_h as usize * 4];
    for y in 0..target_h {
        for x in 0..target_w {
            let source_x = (u64::from(x) * u64::from(width) / u64::from(target_w)) as u32;
            let source_y = (u64::from(y) * u64::from(height) / u64::from(target_h)) as u32;
            let pixel = image.get_pixel(source_x.min(width - 1), source_y.min(height - 1));
            let at = (y as usize * target_w as usize + x as usize) * 4;
            pixels[at..at + 4].copy_from_slice(&pixel.0);
        }
    }
    (target_w, target_h, pixels)
}

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn svg_icon(bytes: &[u8]) -> Option<ToolIcon> {
    let text = std::str::from_utf8(bytes).ok()?.trim().to_string();
    if text.len() > 256 * 1024 || !text.contains("<svg") {
        return None;
    }
    let folded = text.to_ascii_lowercase();
    if folded.contains("<script") || folded.contains("javascript:") {
        return None;
    }
    Some(ToolIcon::Svg(text))
}

/// PNG payload embedded in an `.icns`, preferring a size close to the toolbar.
#[cfg(any(test, target_os = "macos"))]
fn png_from_icns(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 8 || &bytes[..4] != b"icns" {
        return None;
    }
    let total = u32::from_be_bytes(bytes[4..8].try_into().ok()?) as usize;
    if total < 8 || total > bytes.len() {
        return None;
    }
    const PREFERRED: [&[u8]; 8] = [
        b"ic12", b"ic11", b"icp6", b"icp5", b"ic13", b"ic08", b"ic07", b"icp4",
    ];
    let mut found: Vec<(&[u8], &[u8])> = Vec::new();
    let mut offset = 8;
    while offset + 8 <= total {
        let kind = &bytes[offset..offset + 4];
        let len = u32::from_be_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        if len < 8 || offset.checked_add(len)? > total {
            return None;
        }
        let data = &bytes[offset + 8..offset + len];
        if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            found.push((kind, data));
        }
        offset += len;
    }
    let png = PREFERRED.iter().find_map(|kind| {
        found
            .iter()
            .find(|(found_kind, _)| found_kind == kind)
            .map(|(_, data)| *data)
    })?;
    Some(png.to_vec())
}

#[cfg(any(test, target_os = "macos"))]
fn app_bundle(path: &Path) -> Option<PathBuf> {
    let mut current = Some(path.to_path_buf());
    while let Some(dir) = current {
        if dir.extension().and_then(|ext| ext.to_str()) == Some("app") {
            return Some(dir);
        }
        current = dir.parent().map(Path::to_path_buf);
    }
    None
}

#[cfg(any(test, target_os = "macos"))]
fn plist_icon_name(xml: &str) -> Option<String> {
    let key = xml.find("<key>CFBundleIconFile</key>")?;
    let rest = xml.get(key..)?;
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest.get(start..)?.find("</string>")?;
    let name = rest[start..start + end].trim();
    if name.is_empty()
        || name.len() > 128
        || name.contains(['/', '\\', '\0'])
        || name.contains("..")
    {
        return None;
    }
    Some(name.to_string())
}

#[cfg(any(test, target_os = "macos"))]
fn macos_icon(path: &Path) -> Option<ToolIcon> {
    let bundle = app_bundle(path)?;
    let resources = bundle.join("Contents/Resources");
    let preferred = read_limited(&bundle.join("Contents/Info.plist"), 256 * 1024)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|xml| plist_icon_name(&xml));
    let mut candidates = Vec::new();
    if let Some(name) = preferred {
        let file = if name.to_ascii_lowercase().ends_with(".icns") {
            name
        } else {
            format!("{name}.icns")
        };
        candidates.push(resources.join(file));
    }
    candidates.push(resources.join("AppIcon.icns"));
    if let Ok(entries) = std::fs::read_dir(&resources) {
        for entry in entries.flatten().take(32) {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("icns") {
                candidates.push(path);
            }
        }
    }
    for candidate in candidates {
        let Some(bytes) = read_limited(&candidate, MAX_READ) else {
            continue;
        };
        if let Some(png) = png_from_icns(&bytes).and_then(|png| raster_icon(&png)) {
            return Some(png);
        }
    }
    None
}

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn desktop_icon_key(text: &str) -> Option<String> {
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(section) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            if in_entry {
                break;
            }
            in_entry = section.eq_ignore_ascii_case("Desktop Entry");
            continue;
        }
        if in_entry && let Some(value) = line.strip_prefix("Icon=") {
            let value = value.trim();
            if !value.is_empty() && value.len() <= 512 && !value.contains('\0') {
                return Some(value.to_string());
            }
        }
    }
    None
}

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn load_icon_file(path: &Path) -> Option<ToolIcon> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" => raster_icon(&read_limited(path, MAX_READ)?),
        "svg" => svg_icon(&read_limited(path, 256 * 1024)?),
        _ => None,
    }
}

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn load_named_icon(name: &str, data_dirs: &[PathBuf]) -> Option<ToolIcon> {
    if name.is_empty() || name.contains("..") || name.contains('\0') {
        return None;
    }
    if name.contains('/') || name.contains('\\') {
        return load_icon_file(Path::new(name));
    }
    const SIZES: [&str; 6] = ["48x48", "32x32", "64x64", "128x128", "256x256", "scalable"];
    for dir in data_dirs {
        for size in SIZES {
            for extension in ["png", "svg"] {
                let path = dir
                    .join("icons/hicolor")
                    .join(size)
                    .join("apps")
                    .join(format!("{name}.{extension}"));
                if let Some(icon) = load_icon_file(&path) {
                    return Some(icon);
                }
            }
        }
        for extension in ["png", "svg"] {
            let path = dir.join("pixmaps").join(format!("{name}.{extension}"));
            if let Some(icon) = load_icon_file(&path) {
                return Some(icon);
            }
        }
    }
    None
}

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn linux_icon_in(names: &[&str], data_dirs: &[PathBuf]) -> Option<ToolIcon> {
    for name in names {
        for dir in data_dirs {
            let desktop = dir.join("applications").join(format!("{name}.desktop"));
            let Some(bytes) = read_limited(&desktop, 64 * 1024) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let Some(icon_name) = desktop_icon_key(&text) else {
                continue;
            };
            if let Some(icon) = load_named_icon(&icon_name, data_dirs) {
                return Some(icon);
            }
        }
        if let Some(icon) = load_named_icon(name, data_dirs) {
            return Some(icon);
        }
    }
    None
}

#[cfg(all(unix, not(target_os = "macos")))]
fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = dirs::home_dir() {
        let local = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"));
        dirs.push(local);
        dirs.push(home.join(".local/share/flatpak/exports/share"));
    }
    let extra = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
    for part in extra.split(':') {
        let path = PathBuf::from(part);
        if path.is_absolute() {
            dirs.push(path);
        }
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share"));
    dirs.push(PathBuf::from("/var/lib/snapd/desktop"));
    dirs
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_icon(names: &[&str]) -> Option<ToolIcon> {
    linux_icon_in(names, &data_dirs())
}

#[cfg(any(test, windows))]
struct ResourceSpan {
    raw_offset: u32,
    raw_size: usize,
    rva: u32,
}

#[cfg(any(test, windows))]
fn resource_span(header: &[u8]) -> Option<ResourceSpan> {
    if header.len() < 0x40 || &header[..2] != b"MZ" {
        return None;
    }
    let lfanew = u32::from_le_bytes(header.get(0x3c..0x40)?.try_into().ok()?) as usize;
    if lfanew.checked_add(24)? > header.len() || &header.get(lfanew..lfanew + 4)? != b"PE\0\0" {
        return None;
    }
    let coff = lfanew + 4;
    let sections = u16::from_le_bytes(header.get(coff + 2..coff + 4)?.try_into().ok()?) as usize;
    let optional_size =
        u16::from_le_bytes(header.get(coff + 16..coff + 18)?.try_into().ok()?) as usize;
    if sections > 96 || optional_size > 4096 {
        return None;
    }
    let optional = coff + 20;
    if optional.checked_add(optional_size)? > header.len() {
        return None;
    }
    let magic = u16::from_le_bytes(header.get(optional..optional + 2)?.try_into().ok()?);
    let (directories_at, count_at) = match magic {
        0x10b => (96usize, 92usize),
        0x20b => (112usize, 108usize),
        _ => return None,
    };
    if count_at + 4 > optional_size {
        return None;
    }
    let directory_count = u32::from_le_bytes(
        header
            .get(optional + count_at..optional + count_at + 4)?
            .try_into()
            .ok()?,
    ) as usize;
    if directory_count < 3 {
        return None;
    }
    let resource_at = optional + directories_at + 16;
    if resource_at + 8 > optional + optional_size {
        return None;
    }
    let resource_rva =
        u32::from_le_bytes(header.get(resource_at..resource_at + 4)?.try_into().ok()?);
    let resource_size = u32::from_le_bytes(
        header
            .get(resource_at + 4..resource_at + 8)?
            .try_into()
            .ok()?,
    );
    if resource_rva == 0 || resource_size == 0 || resource_size > 8 * 1024 * 1024 {
        return None;
    }
    let table = optional + optional_size;
    let table_end = table.checked_add(sections.checked_mul(40)?)?;
    if table_end > header.len() {
        return None;
    }
    for index in 0..sections {
        let section = table + index * 40;
        let virtual_size =
            u32::from_le_bytes(header.get(section + 8..section + 12)?.try_into().ok()?);
        let virtual_address =
            u32::from_le_bytes(header.get(section + 12..section + 16)?.try_into().ok()?);
        let raw_size = u32::from_le_bytes(header.get(section + 16..section + 20)?.try_into().ok()?);
        let raw_pointer =
            u32::from_le_bytes(header.get(section + 20..section + 24)?.try_into().ok()?);
        let span = virtual_size.max(raw_size);
        if resource_rva < virtual_address || resource_rva - virtual_address >= span {
            continue;
        }
        let delta = resource_rva - virtual_address;
        let raw_offset = raw_pointer.checked_add(delta)?;
        let available = raw_size.saturating_sub(delta);
        let take = u64::from(resource_size).min(u64::from(available)) as usize;
        if take == 0 {
            return None;
        }
        return Some(ResourceSpan {
            raw_offset,
            raw_size: take,
            rva: resource_rva,
        });
    }
    None
}

#[cfg(any(test, windows))]
fn entry_offset(section: &[u8], directory: usize, id: u32) -> Option<u32> {
    let header = section.get(directory..directory + 16)?;
    let named = u16::from_le_bytes(header[12..14].try_into().ok()?) as usize;
    let ids = u16::from_le_bytes(header[14..16].try_into().ok()?) as usize;
    if named > 256 || ids > 4096 {
        return None;
    }
    let start = directory
        .checked_add(16)?
        .checked_add(named.checked_mul(8)?)?;
    for index in 0..ids {
        let at = start.checked_add(index.checked_mul(8)?)?;
        let entry = section.get(at..at + 8)?;
        let entry_id = u32::from_le_bytes(entry[..4].try_into().ok()?);
        if entry_id & 0x8000_0000 == 0 && entry_id == id {
            return Some(u32::from_le_bytes(entry[4..8].try_into().ok()?));
        }
    }
    None
}

#[cfg(any(test, windows))]
fn resource_bytes(section: &[u8], section_rva: u32, type_id: u16, name_id: u16) -> Option<&[u8]> {
    let type_offset = (entry_offset(section, 0, u32::from(type_id))? & 0x7fff_ffff) as usize;
    if entry_offset(section, 0, u32::from(type_id))? & 0x8000_0000 == 0 {
        return None;
    }
    let name_entry = entry_offset(section, type_offset, u32::from(name_id))?;
    if name_entry & 0x8000_0000 == 0 {
        return None;
    }
    let name_offset = (name_entry & 0x7fff_ffff) as usize;
    let language = section.get(name_offset..name_offset + 16)?;
    let named = u16::from_le_bytes(language[12..14].try_into().ok()?) as usize;
    let ids = u16::from_le_bytes(language[14..16].try_into().ok()?) as usize;
    if ids == 0 || named > 64 {
        return None;
    }
    let at = name_offset
        .checked_add(16)?
        .checked_add(named.checked_mul(8)?)?;
    let offset = u32::from_le_bytes(section.get(at + 4..at + 8)?.try_into().ok()?);
    if offset & 0x8000_0000 != 0 {
        return None;
    }
    let data = section.get(offset as usize..offset as usize + 16)?;
    let rva = u32::from_le_bytes(data[..4].try_into().ok()?);
    let size = u32::from_le_bytes(data[4..8].try_into().ok()?);
    if size == 0 || size > MAX_READ as u32 {
        return None;
    }
    let start = rva.checked_sub(section_rva)? as usize;
    section.get(start..start.checked_add(size as usize)?)
}

#[cfg(any(test, windows))]
fn group_icon_ids(group: &[u8]) -> Vec<u16> {
    if group.len() < 6 {
        return Vec::new();
    }
    let count = u16::from_le_bytes(group[4..6].try_into().unwrap_or([0, 0])) as usize;
    if count == 0 || count > 64 || group[2..4] != [1, 0] {
        return Vec::new();
    }
    let mut ranked = Vec::new();
    for index in 0..count {
        let at = 6 + index * 14;
        let Some(entry) = group.get(at..at + 14) else {
            break;
        };
        let mut width = u32::from(entry[0]);
        if width == 0 {
            width = 256;
        }
        let bits = u16::from_le_bytes(entry[6..8].try_into().unwrap_or([0, 0]));
        let id = u16::from_le_bytes(entry[12..14].try_into().unwrap_or([0, 0]));
        let distance = (width as i32 - 32).abs();
        let score = if bits >= 32 {
            10_000 - distance
        } else {
            1_000 - distance
        };
        ranked.push((score, id));
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    ranked.into_iter().map(|(_, id)| id).collect()
}

#[cfg(any(test, windows))]
fn dib_icon(dib: &[u8]) -> Option<ToolIcon> {
    if dib.len() < 40 {
        return None;
    }
    let header = u32::from_le_bytes(dib.get(..4)?.try_into().ok()?);
    if header < 40 {
        return None;
    }
    let width = u32::try_from(i32::from_le_bytes(dib.get(4..8)?.try_into().ok()?)).ok()?;
    let stored_height = i32::from_le_bytes(dib.get(8..12)?.try_into().ok()?);
    if width == 0 || width > 256 || stored_height <= 1 {
        return None;
    }
    let height = (stored_height as u32) / 2;
    if height == 0 || height > 256 {
        return None;
    }
    let bit_count = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = u32::from_le_bytes(dib.get(16..20)?.try_into().ok()?);
    if bit_count != 32 || compression != 0 {
        return None;
    }
    let pixels_at = header as usize;
    let stride = width as usize * 4;
    let xor_bytes = stride.checked_mul(height as usize)?;
    if dib.len() < pixels_at.checked_add(xor_bytes)? {
        return None;
    }
    let mut pixels = vec![0u8; xor_bytes];
    for y in 0..height as usize {
        let source_y = height as usize - 1 - y;
        let source = pixels_at + source_y * stride;
        for x in 0..width as usize {
            let from = source + x * 4;
            let to = (y * width as usize + x) * 4;
            pixels[to] = dib[from + 2];
            pixels[to + 1] = dib[from + 1];
            pixels[to + 2] = dib[from];
            pixels[to + 3] = dib[from + 3];
        }
    }
    Some(ToolIcon::Rgba {
        width,
        height,
        pixels,
    })
}

#[cfg(any(test, windows))]
fn icon_from_resource(section: &[u8], section_rva: u32) -> Option<ToolIcon> {
    // RT_GROUP_ICON is 14. The first group is the executable icon.
    let group = resource_bytes(section, section_rva, 14, first_resource_id(section, 14)?)?;
    for id in group_icon_ids(group) {
        let Some(bytes) = resource_bytes(section, section_rva, 3, id) else {
            continue;
        };
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            && let Some(icon) = raster_icon(bytes)
        {
            return Some(icon);
        }
        if let Some(icon) = dib_icon(bytes) {
            return Some(icon);
        }
    }
    None
}

#[cfg(any(test, windows))]
fn first_resource_id(section: &[u8], type_id: u16) -> Option<u16> {
    let type_entry = entry_offset(section, 0, u32::from(type_id))?;
    if type_entry & 0x8000_0000 == 0 {
        return None;
    }
    let directory = (type_entry & 0x7fff_ffff) as usize;
    let header = section.get(directory..directory + 16)?;
    let named = u16::from_le_bytes(header[12..14].try_into().ok()?) as usize;
    let ids = u16::from_le_bytes(header[14..16].try_into().ok()?) as usize;
    if ids == 0 {
        return None;
    }
    let at = directory
        .checked_add(16)?
        .checked_add(named.checked_mul(8)?)?;
    let id = u32::from_le_bytes(section.get(at..at + 4)?.try_into().ok()?);
    u16::try_from(id).ok()
}

#[cfg(test)]
fn icon_from_pe_bytes(file: &[u8]) -> Option<ToolIcon> {
    let span = resource_span(file)?;
    let start = span.raw_offset as usize;
    let section = file.get(start..start.checked_add(span.raw_size)?)?;
    icon_from_resource(section, span.rva)
}

#[cfg(windows)]
fn windows_icon(path: &Path) -> Option<ToolIcon> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if !(64..512 * 1024 * 1024).contains(&len) {
        return None;
    }
    let header_len = len.min(256 * 1024) as usize;
    let mut header = vec![0u8; header_len];
    file.read_exact(&mut header).ok()?;
    let span = resource_span(&header)?;
    if span.raw_offset as u64 + span.raw_size as u64 > len {
        return None;
    }
    let section = if span.raw_offset as usize + span.raw_size <= header.len() {
        header[span.raw_offset as usize..span.raw_offset as usize + span.raw_size].to_vec()
    } else {
        file.seek(SeekFrom::Start(u64::from(span.raw_offset)))
            .ok()?;
        let mut section = vec![0u8; span.raw_size];
        file.read_exact(&mut section).ok()?;
        section
    };
    icon_from_resource(&section, span.rva)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png() -> Vec<u8> {
        colored_png([7, 8, 9, 255])
    }

    #[test]
    fn unknown_tools_have_no_icon() {
        assert!(terminal_icon("not-a-real-terminal").is_none());
        assert!(editor_icon("notepad").is_none());
        assert!(editor_icon("").is_none());
    }

    #[test]
    fn icns_prefers_the_toolbar_sized_png() {
        let large = colored_png([1, 2, 3, 255]);
        let small = colored_png([7, 8, 9, 255]);
        let mut bytes = Vec::new();
        let large_chunk = wrap_icns(b"ic08", &large);
        let small_chunk = wrap_icns(b"ic12", &small);
        let total = 8 + (large_chunk.len() - 8) + (small_chunk.len() - 8);
        bytes.extend_from_slice(b"icns");
        bytes.extend_from_slice(&(total as u32).to_be_bytes());
        bytes.extend_from_slice(&large_chunk[8..]);
        bytes.extend_from_slice(&small_chunk[8..]);
        assert_eq!(png_from_icns(&bytes).unwrap(), small);
    }

    fn colored_png(pixel: [u8; 4]) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba(pixel));
        let mut png = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    fn wrap_icns(kind: &[u8; 4], png: &[u8]) -> Vec<u8> {
        let chunk = 8 + png.len();
        let total = 8 + chunk;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"icns");
        bytes.extend_from_slice(&(total as u32).to_be_bytes());
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(&(chunk as u32).to_be_bytes());
        bytes.extend_from_slice(png);
        bytes
    }

    #[test]
    fn macos_bundle_icon_comes_from_the_plist_name() {
        let root = tempfile::tempdir().unwrap();
        let bundle = root.path().join("Tool.app");
        let resources = bundle.join("Contents/Resources");
        std::fs::create_dir_all(&resources).unwrap();
        std::fs::write(
            bundle.join("Contents/Info.plist"),
            r#"<?xml version="1.0"?>
            <plist><dict>
            <key>CFBundleIconFile</key><string>AppIcon</string>
            </dict></plist>"#,
        )
        .unwrap();
        std::fs::write(
            resources.join("AppIcon.icns"),
            wrap_icns(b"ic11", &tiny_png()),
        )
        .unwrap();
        let binary = bundle.join("Contents/MacOS/tool");
        std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
        std::fs::write(&binary, b"bin").unwrap();
        assert!(matches!(macos_icon(&binary), Some(ToolIcon::Rgba { .. })));
        assert!(macos_icon(&bundle).is_some());
    }

    #[test]
    fn desktop_icon_key_stays_in_the_entry_group() {
        let text = "[Desktop Entry]\nName=Kitty\nIcon=kitty\n\n[Desktop Action New]\nIcon=other\n";
        assert_eq!(desktop_icon_key(text).as_deref(), Some("kitty"));
        assert!(desktop_icon_key("[Desktop Action]\nIcon=other\n").is_none());
    }

    #[test]
    fn linux_icon_uses_the_desktop_files_png() {
        let root = tempfile::tempdir().unwrap();
        let apps = root.path().join("applications");
        let icons = root.path().join("icons/hicolor/48x48/apps");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(
            apps.join("net.kovidgoyal.kitty.desktop"),
            "[Desktop Entry]\nIcon=kitty\n",
        )
        .unwrap();
        std::fs::write(icons.join("kitty.png"), tiny_png()).unwrap();
        let icon = linux_icon_in(&["net.kovidgoyal.kitty"], &[root.path().to_path_buf()]).unwrap();
        assert!(matches!(
            icon,
            ToolIcon::Rgba {
                width: 1,
                height: 1,
                ..
            }
        ));
    }

    #[test]
    fn linux_icon_rejects_script_svg() {
        let root = tempfile::tempdir().unwrap();
        let icons = root.path().join("icons/hicolor/scalable/apps");
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(
            icons.join("zed.svg"),
            "<svg><script>alert(1)</script></svg>",
        )
        .unwrap();
        assert!(linux_icon_in(&["zed"], &[root.path().to_path_buf()]).is_none());
        std::fs::write(
            icons.join("zed.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        )
        .unwrap();
        assert!(matches!(
            linux_icon_in(&["zed"], &[root.path().to_path_buf()]),
            Some(ToolIcon::Svg(_))
        ));
    }

    #[test]
    fn dib_icon_converts_bottom_up_bgra() {
        let mut dib = vec![0u8; 44];
        dib[..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[40] = 1;
        dib[41] = 2;
        dib[42] = 3;
        dib[43] = 255;
        match dib_icon(&dib).unwrap() {
            ToolIcon::Rgba {
                width,
                height,
                pixels,
            } => {
                assert_eq!((width, height), (1, 1));
                assert_eq!(pixels, [3, 2, 1, 255]);
            }
            ToolIcon::Svg(_) => panic!("bitmap icon"),
        }
    }

    #[test]
    fn pe_icon_resource_returns_the_embedded_png() {
        let png = tiny_png();
        let pe = pe_with_png(&png);
        match icon_from_pe_bytes(&pe).unwrap() {
            ToolIcon::Rgba { pixels, .. } => assert_eq!(pixels, [7, 8, 9, 255]),
            ToolIcon::Svg(_) => panic!("png resource"),
        }
    }

    fn pe_with_png(png: &[u8]) -> Vec<u8> {
        let mut group = vec![0, 0, 1, 0, 1, 0];
        group.extend_from_slice(&[32, 32, 0, 0, 1, 0, 32, 0]);
        group.extend_from_slice(&(png.len() as u32).to_le_bytes());
        group.extend_from_slice(&1u16.to_le_bytes());

        // Resource directories, then the PNG, then the group directory.
        let png_at = 160usize;
        let group_at = png_at + png.len();
        let mut section = vec![0u8; group_at + group.len()];
        write_dir(
            &mut section,
            0,
            &[(3, 0x8000_0000 | 32), (14, 0x8000_0000 | 80)],
        );
        write_dir(&mut section, 32, &[(1, 0x8000_0000 | 56)]);
        write_dir(&mut section, 56, &[(0x409, 128)]);
        write_dir(&mut section, 80, &[(1, 0x8000_0000 | 104)]);
        write_dir(&mut section, 104, &[(0x409, 144)]);
        write_data(&mut section, 128, 0x1000 + png_at as u32, png.len() as u32);
        write_data(
            &mut section,
            144,
            0x1000 + group_at as u32,
            group.len() as u32,
        );
        section[png_at..group_at].copy_from_slice(png);
        section[group_at..].copy_from_slice(&group);

        let mut file = vec![0u8; 0x200 + section.len()];
        file[0] = b'M';
        file[1] = b'Z';
        file[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        file[0x40..0x44].copy_from_slice(b"PE\0\0");
        file[0x46..0x48].copy_from_slice(&1u16.to_le_bytes()); // one section
        file[0x54..0x56].copy_from_slice(&136u16.to_le_bytes()); // optional header size
        file[0x58..0x5a].copy_from_slice(&0x20bu16.to_le_bytes()); // PE32+
        file[0xc4..0xc8].copy_from_slice(&16u32.to_le_bytes()); // data directory count
        let resource_dir = 0x58 + 112 + 16;
        file[resource_dir..resource_dir + 4].copy_from_slice(&0x1000u32.to_le_bytes());
        file[resource_dir + 4..resource_dir + 8]
            .copy_from_slice(&(section.len() as u32).to_le_bytes());
        let section_header = 0x40 + 4 + 20 + 136;
        file[section_header + 12..section_header + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        file[section_header + 16..section_header + 20]
            .copy_from_slice(&(section.len() as u32).to_le_bytes());
        file[section_header + 20..section_header + 24].copy_from_slice(&0x200u32.to_le_bytes());
        file[0x200..0x200 + section.len()].copy_from_slice(&section);
        file
    }

    fn write_dir(section: &mut [u8], at: usize, entries: &[(u32, u32)]) {
        section[at + 12..at + 14].copy_from_slice(&0u16.to_le_bytes());
        section[at + 14..at + 16].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        for (index, (id, offset)) in entries.iter().enumerate() {
            let entry = at + 16 + index * 8;
            section[entry..entry + 4].copy_from_slice(&id.to_le_bytes());
            section[entry + 4..entry + 8].copy_from_slice(&offset.to_le_bytes());
        }
    }

    fn write_data(section: &mut [u8], at: usize, rva: u32, size: u32) {
        section[at..at + 4].copy_from_slice(&rva.to_le_bytes());
        section[at + 4..at + 8].copy_from_slice(&size.to_le_bytes());
    }
}
