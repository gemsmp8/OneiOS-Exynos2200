// SPDX-License-Identifier: MIT
//! Read-only inspection of the loaded SGPU module metadata and DMA-heap nodes.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

fn slice(bytes: &[u8], at: usize, len: usize) -> Option<&[u8]> {
    bytes.get(at..at.checked_add(len)?)
}

fn u16le(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(slice(bytes, at, 2)?.try_into().ok()?))
}

fn u32le(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(slice(bytes, at, 4)?.try_into().ok()?))
}

fn u64le(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(slice(bytes, at, 8)?.try_into().ok()?))
}

fn align4(n: usize) -> Option<usize> {
    n.checked_add(3).map(|v| v & !3)
}

fn note_build_id(notes: &[u8]) -> Option<String> {
    let mut at = 0usize;
    while at.checked_add(12)? <= notes.len() {
        let namesz = u32le(notes, at)? as usize;
        let descsz = u32le(notes, at + 4)? as usize;
        let kind = u32le(notes, at + 8)?;
        at += 12;
        let name_end = at.checked_add(namesz)?;
        let name = notes.get(at..name_end)?;
        at = at.checked_add(align4(namesz)?)?;
        let desc_end = at.checked_add(descsz)?;
        let desc = notes.get(at..desc_end)?;
        at = at.checked_add(align4(descsz)?)?;
        if kind == 3 && name == b"GNU\0" && !desc.is_empty() {
            return Some(desc.iter().map(|b| format!("{b:02x}")).collect());
        }
    }
    None
}

#[derive(Default)]
struct ModuleMetadata {
    build_id: Option<String>,
    vermagic: Option<String>,
}

fn module_metadata(elf: &[u8]) -> Option<ModuleMetadata> {
    if slice(elf, 0, 4)? != b"\x7fELF" || elf.get(4) != Some(&2) || elf.get(5) != Some(&1) {
        return None;
    }
    let shoff = usize::try_from(u64le(elf, 40)?).ok()?;
    let shentsize = u16le(elf, 58)? as usize;
    let shnum = u16le(elf, 60)? as usize;
    let shstrndx = u16le(elf, 62)? as usize;
    if shentsize < 64 || shnum == 0 || shstrndx >= shnum {
        return None;
    }
    let section = |index: usize| -> Option<(u32, u32, usize, usize)> {
        let at = shoff.checked_add(index.checked_mul(shentsize)?)?;
        Some((
            u32le(elf, at)?,
            u32le(elf, at + 4)?,
            usize::try_from(u64le(elf, at + 24)?).ok()?,
            usize::try_from(u64le(elf, at + 32)?).ok()?,
        ))
    };
    let (_, _, names_at, names_len) = section(shstrndx)?;
    let names = slice(elf, names_at, names_len)?;
    let mut result = ModuleMetadata::default();
    for i in 0..shnum {
        let (name_off, kind, data_at, data_len) = section(i)?;
        let name_at = name_off as usize;
        let name_tail = names.get(name_at..)?;
        let name_len = name_tail.iter().position(|b| *b == 0).unwrap_or(name_tail.len());
        let name = &name_tail[..name_len];
        let data = slice(elf, data_at, data_len)?;
        if name == b".note.gnu.build-id" || kind == 7 {
            result.build_id = result.build_id.or_else(|| note_build_id(data));
        }
        if name == b".modinfo" {
            result.vermagic = data
                .split(|b| *b == 0)
                .find_map(|field| field.strip_prefix(b"vermagic="))
                .map(|v| String::from_utf8_lossy(v).into_owned());
        }
    }
    Some(result)
}

fn module_candidates() -> Vec<PathBuf> {
    const ROOTS: &[&str] = &[
        "/vendor/lib/modules",
        "/vendor_dlkm/lib/modules",
        "/odm/lib/modules",
        "/system/lib/modules",
        "/system_dlkm/lib/modules",
        "/lib/modules",
    ];
    let mut found = Vec::new();
    let mut stack: Vec<(PathBuf, u8)> = ROOTS.iter().map(|p| (PathBuf::from(p), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() && depth < 5 {
                stack.push((path, depth + 1));
            } else if (kind.is_file() || kind.is_symlink() && path.is_file())
                && entry.file_name().to_string_lossy().starts_with("sgpu.ko")
                && found.len() < 32
            {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn read_text(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn display_module_file(path: &Path, out: &mut Vec<String>) {
    out.push(format!("module candidate: {}", path.display()));
    if path.extension().is_some_and(|ext| matches!(ext.to_str(), Some("xz" | "gz" | "zst"))) {
        out.push(
            "  ELF metadata: unavailable (compressed module; sysfs build-id may still identify the loaded module)"
                .into(),
        );
        return;
    }
    let Ok(meta) = fs::metadata(path) else {
        out.push("  ELF metadata: unreadable".into());
        return;
    };
    if meta.len() > 128 << 20 {
        out.push("  ELF metadata: skipped (file exceeds 128 MiB safety bound)".into());
        return;
    }
    match fs::read(path).ok().and_then(|b| module_metadata(&b)) {
        Some(m) => {
            out.push(format!("  build-id: {}", m.build_id.as_deref().unwrap_or("not present")));
            out.push(format!("  vermagic: {}", m.vermagic.as_deref().unwrap_or("not present")));
        }
        None => out.push(
            "  ELF metadata: unavailable (not a readable little-endian ELF64 module with section metadata)".into(),
        ),
    }
}

pub fn report() -> Vec<String> {
    let mut out = vec!["SGPU provenance and heap inspection (read-only)".into()];
    out.push(format!(
        "kernel release: {}",
        read_text("/proc/sys/kernel/osrelease").unwrap_or_else(|| "unavailable".into())
    ));
    let module_line = fs::read_to_string("/proc/modules")
        .ok()
        .and_then(|s| s.lines().find(|line| line.starts_with("sgpu ")).map(str::to_owned));
    out.push(format!(
        "loaded module /proc/modules: {}",
        module_line.as_deref().unwrap_or("not listed (built-in, hidden, or unavailable)")
    ));
    for field in ["version", "srcversion", "taint", "initstate"] {
        let path = format!("/sys/module/sgpu/{field}");
        out.push(format!("{field}: {}", read_text(&path).unwrap_or_else(|| "unavailable".into())));
    }
    let sysfs_note = "/sys/module/sgpu/notes/.note.gnu.build-id";
    let loaded_build_id = fs::read(sysfs_note).ok().and_then(|bytes| note_build_id(&bytes));
    out.push(format!("loaded module build-id (sysfs note): {}", loaded_build_id.as_deref().unwrap_or("unavailable")));

    let files = module_candidates();
    if files.is_empty() {
        out.push("module file candidates: none found in standard Android module directories".into());
    } else {
        for path in &files {
            display_module_file(path, &mut out);
        }
        out.push("note: candidate-file vermagic/build-id cannot be attributed to the loaded module without a matching loaded build-id".into());
    }
    out.push("installed SGPU source provenance: UNVERIFIED by this report; compare loaded build-id, module hash, vermagic and kernel config with the audited GZD7 artifacts".into());

    let heap_dir = Path::new("/dev/dma_heap");
    if heap_dir.is_dir() {
        let mut heaps: Vec<PathBuf> = fs::read_dir(heap_dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        heaps.sort();
        if heaps.is_empty() {
            out.push("DMA-heap nodes: directory exists but contains no visible entries".into());
        }
        for path in heaps {
            match fs::metadata(&path) {
                Ok(m) => out.push(format!(
                    "DMA-heap node: {} mode={:o} uid={} gid={} rdev={}",
                    path.display(),
                    m.mode() & 0o7777,
                    m.uid(),
                    m.gid(),
                    m.rdev()
                )),
                Err(e) => out.push(format!("DMA-heap node: {} metadata error: {e}", path.display())),
            }
        }
    } else {
        out.push("DMA-heap nodes: /dev/dma_heap unavailable".into());
    }
    out.push(format!(
        "Samsung heap pool information: {} KiB",
        read_text("/sys/kernel/dma_heap/total_pools_kb").unwrap_or_else(|| "unavailable".into())
    ));
    out.push("source requirement: the audited Samsung system heap exporter provides dma_buf_ops.get_flags; the SGPU importer calls it without a NULL/return check".into());
    out.push(
        "safety: no heap allocation, DMA-BUF import, GPU mapping, context creation, or submission was attempted"
            .into(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gnu_build_id_note() {
        let mut note = Vec::new();
        note.extend_from_slice(&4u32.to_le_bytes());
        note.extend_from_slice(&4u32.to_le_bytes());
        note.extend_from_slice(&3u32.to_le_bytes());
        note.extend_from_slice(b"GNU\0");
        note.extend_from_slice(&[0x01, 0xab, 0x10, 0xff]);
        assert_eq!(note_build_id(&note).as_deref(), Some("01ab10ff"));
    }
}
