// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Felix Spindler <f-spindler@pm.me>

// Embeds everything under web/ into the binary and, for Windows, the app
// icon plus version details (shown in Explorer and Task Manager).
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
    let mut entries: Vec<_> = fs::read_dir(dir).expect("web dir").flatten().collect();
    entries.sort_by_key(|e| e.path());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            walk(&p, base, out);
        } else {
            let rel = p
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let mime = match p.extension().and_then(|x| x.to_str()).unwrap_or("") {
                "html" => "text/html; charset=utf-8",
                "js" => "text/javascript; charset=utf-8",
                "css" => "text/css; charset=utf-8",
                "svg" => "image/svg+xml",
                "png" => "image/png",
                "ico" => "image/x-icon",
                "json" | "webmanifest" => "application/manifest+json",
                "woff2" => "font/woff2",
                "txt" => "text/plain; charset=utf-8",
                _ => "application/octet-stream",
            };
            let abs = fs::canonicalize(&p).unwrap();
            out.push(format!(
                "    ({:?}, include_bytes!({:?}), {:?}),",
                rel,
                abs.to_string_lossy(),
                mime
            ));
        }
    }
}

/// The git to run: the one on the PATH, else the one GitHub Desktop brings
/// along (machines with only GitHub Desktop otherwise built without a number).
fn git_program() -> Option<PathBuf> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let works = |p: &Path| {
                Command::new(p)
                    .arg("--version")
                    .output()
                    .is_ok_and(|o| o.status.success())
            };
            let on_path = Path::new("git");
            if works(on_path) {
                return Some(on_path.to_path_buf());
            }
            github_desktop_gits()
                .into_iter()
                .find(|p| p.is_file() && works(p))
        })
        .clone()
}

/// Where GitHub Desktop keeps its git, newest version first.
fn github_desktop_gits() -> Vec<PathBuf> {
    if cfg!(windows) {
        let Some(base) = env::var_os("LOCALAPPDATA") else {
            return Vec::new();
        };
        let mut apps: Vec<PathBuf> = fs::read_dir(Path::new(&base).join("GitHubDesktop"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("app-"))
            })
            .collect();
        let key = |p: &PathBuf| -> Vec<u32> {
            p.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .trim_start_matches("app-")
                .split('.')
                .map(|x| x.parse().unwrap_or(0))
                .collect()
        };
        apps.sort_by_key(|p| std::cmp::Reverse(key(p)));
        apps.into_iter()
            .map(|a| a.join("resources/app/git/cmd/git.exe"))
            .collect()
    } else if cfg!(target_os = "macos") {
        let home = env::var_os("HOME").unwrap_or_default();
        [
            PathBuf::from("/Applications"),
            Path::new(&home).join("Applications"),
        ]
        .iter()
        .map(|r| r.join("GitHub Desktop.app/Contents/Resources/app/git/bin/git"))
        .collect()
    } else {
        Vec::new()
    }
}

fn git(args: &[&str]) -> Option<String> {
    Command::new(git_program()?)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The current commit straight from `.git`, for machines without any git.
fn commit_from_dot_git() -> Option<String> {
    let head = fs::read_to_string(".git/HEAD").ok()?;
    let head = head.trim();
    let full = match head.strip_prefix("ref: ") {
        None => head.to_string(),
        Some(name) => match fs::read_to_string(format!(".git/{name}")) {
            Ok(id) => id.trim().to_string(),
            Err(_) => fs::read_to_string(".git/packed-refs")
                .ok()?
                .lines()
                .find_map(|l| l.strip_suffix(name).map(|id| id.trim().to_string()))?,
        },
    };
    let short: String = full.chars().take(7).collect();
    (short.len() == 7 && short.chars().all(|c| c.is_ascii_hexdigit())).then_some(short)
}

/// Which build this is: `ET_VERSION` (`0.7.1-dev.312` between releases,
/// `0.7.0` for a release) and `ET_COMMIT` (`a1b2c3d`, `.dirty` with
/// uncommitted changes; "dev" without git). `--version` shows
/// `0.7.1-dev.312+a1b2c3d`. Number and commit come from git at every build.
fn build_info() -> (String, String) {
    // HEAD only names the branch; the branch file (or packed-refs) moves with each commit.
    // Only files that exist: cargo treats a missing one as always changed (full rebuild every time).
    let watch = |p: String| {
        if Path::new(&p).is_file() {
            println!("cargo:rerun-if-changed={p}");
        }
    };
    watch(".git/HEAD".into());
    watch(".git/packed-refs".into());
    watch(".git/index".into()); // staging changes `dirty`
    if let Ok(head) = fs::read_to_string(".git/HEAD") {
        if let Some(r) = head.trim().strip_prefix("ref: ") {
            watch(format!(".git/{r}"));
        }
    }
    println!("cargo:rerun-if-changed=src"); // edits change `dirty`
    println!("cargo:rerun-if-env-changed=ET_COMMIT");

    let version = env::var("CARGO_PKG_VERSION").unwrap();
    // A shallow clone knows only some commits: no number beats a wrong one.
    let count = (git(&["rev-parse", "--is-shallow-repository"]).as_deref() == Some("false"))
        .then(|| git(&["rev-list", "--count", "HEAD"]))
        .flatten();
    let shown = match count {
        Some(n) if version.contains('-') => format!("{version}.{n}"),
        _ => version,
    };
    let commit = match env::var("ET_COMMIT") {
        Ok(c) if !c.trim().is_empty() => return (shown, c),
        _ => git(&["rev-parse", "--short=7", "HEAD"])
            .or_else(commit_from_dot_git)
            .unwrap_or_else(|| "dev".into()),
    };
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some();
    (
        shown,
        if dirty {
            format!("{commit}.dirty")
        } else {
            commit
        },
    )
}

fn main() {
    let (version, commit) = build_info();
    println!("cargo:rustc-env=ET_VERSION={version}");
    println!("cargo:rustc-env=ET_COMMIT={commit}");
    windows_resources();
    let web = Path::new("web");
    println!("cargo:rerun-if-changed=web");
    let mut entries = Vec::new();
    walk(web, web, &mut entries);
    let code = format!(
        "pub static ASSETS: &[(&str, &[u8], &str)] = &[\n{}\n];\n",
        entries.join("\n")
    );
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("assets.rs"),
        code,
    )
    .unwrap();
}

// ------------------------------------------------------------ Windows
// A compiled resource file (.res) written by hand – no rc.exe, no crates –
// and handed to the MSVC linker, which accepts .res files directly.

fn le16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn le32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn pad4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}
fn utf16z(v: &mut Vec<u8>, s: &str) {
    for c in s.encode_utf16().chain(Some(0)) {
        le16(v, c);
    }
}

/// One entry of a .res file: header (numeric type and name) + data.
fn res_entry(out: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    le32(out, data.len() as u32);
    le32(out, 32); // header size
    le16(out, 0xFFFF);
    le16(out, kind);
    le16(out, 0xFFFF);
    le16(out, name);
    le32(out, 0); // data version
    le16(out, flags);
    le16(out, if kind == 0 { 0 } else { 0x0409 }); // language: en-US
    le32(out, 0); // version
    le32(out, 0); // characteristics
    out.extend_from_slice(data);
    pad4(out);
}

/// VERSIONINFO node: wLength, wValueLength, wType, key, value, children.
fn ver_node(key: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = Vec::new();
    le16(&mut v, 0);
    le16(&mut v, value_len);
    le16(&mut v, u16::from(text));
    utf16z(&mut v, key);
    pad4(&mut v);
    v.extend_from_slice(value);
    for c in children {
        pad4(&mut v);
        v.extend_from_slice(c);
    }
    let len = v.len() as u16;
    v[0..2].copy_from_slice(&len.to_le_bytes());
    v
}

fn ver_string(key: &str, value: &str) -> Vec<u8> {
    let mut val = Vec::new();
    utf16z(&mut val, value);
    ver_node(key, &val, (val.len() / 2) as u16, true, &[])
}

fn version_info() -> Vec<u8> {
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let n: Vec<u32> = version
        .split(|c: char| !c.is_ascii_digit())
        .take(3)
        .map(|x| x.parse().unwrap_or(0))
        .collect();
    let (ma, mi, pa) = (
        n[0],
        n.get(1).copied().unwrap_or(0),
        n.get(2).copied().unwrap_or(0),
    );
    let mut fixed = Vec::new();
    for x in [
        0xFEEF_04BDu32, // signature
        0x0001_0000,    // structure version
        ma << 16 | mi,  // file version
        pa << 16,
        ma << 16 | mi, // product version
        pa << 16,
        0x3F,        // flags mask
        0,           // flags
        0x0004_0004, // VOS_NT_WINDOWS32
        1,           // VFT_APP
        0,
        0,
        0,
    ] {
        le32(&mut fixed, x);
    }
    let strings = [
        ("CompanyName", "Felix Spindler"),
        ("FileDescription", "Event Timer"),
        ("FileVersion", version.as_str()),
        ("InternalName", "event-timer"),
        (
            "LegalCopyright",
            "\u{a9} 2026 Felix Spindler <f-spindler@pm.me> \u{b7} GPL-3.0-or-later",
        ),
        ("OriginalFilename", "event-timer.exe"),
        ("ProductName", "Event Timer"),
        ("ProductVersion", version.as_str()),
    ]
    .iter()
    .map(|(k, v)| ver_string(k, v))
    .collect::<Vec<_>>();
    let table = ver_node("040904b0", &[], 0, true, &strings);
    let string_info = ver_node("StringFileInfo", &[], 0, true, &[table]);
    let mut translation = Vec::new();
    le16(&mut translation, 0x0409);
    le16(&mut translation, 0x04b0);
    let var = ver_node("Translation", &translation, 4, false, &[]);
    let var_info = ver_node("VarFileInfo", &[], 0, true, &[var]);
    ver_node(
        "VS_VERSION_INFO",
        &fixed,
        52,
        false,
        &[string_info, var_info],
    )
}

/// Icon group + one RT_ICON per image of the .ico, plus VERSIONINFO.
pub fn build_res(ico: &[u8]) -> Vec<u8> {
    let rd16 = |o: usize| u16::from_le_bytes([ico[o], ico[o + 1]]);
    let rd32 = |o: usize| u32::from_le_bytes([ico[o], ico[o + 1], ico[o + 2], ico[o + 3]]);
    let count = rd16(4) as usize;
    let mut res = Vec::new();
    res_entry(&mut res, 0, 0, 0, &[]); // marks a 32-bit .res file
    let mut group = Vec::new();
    le16(&mut group, 0);
    le16(&mut group, 1);
    le16(&mut group, count as u16);
    for i in 0..count {
        let e = 6 + 16 * i;
        let (size, offset) = (rd32(e + 8) as usize, rd32(e + 12) as usize);
        let id = (i + 1) as u16;
        res_entry(&mut res, 3, id, 0x1010, &ico[offset..offset + size]); // RT_ICON
        group.extend_from_slice(&ico[e..e + 8]); // width, height, colours, reserved, planes, bits
        le32(&mut group, size as u32);
        le16(&mut group, id);
    }
    res_entry(&mut res, 14, 1, 0x1030, &group); // RT_GROUP_ICON
    res_entry(&mut res, 16, 1, 0x0030, &version_info()); // RT_VERSION
    res
}

fn windows_resources() {
    println!("cargo:rerun-if-changed=packaging/icon/event-timer.ico");
    let windows_msvc = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let force = env::var_os("EVENT_TIMER_WRITE_RES").is_some(); // lets the .res be checked off Windows
    if !windows_msvc && !force {
        return;
    }
    let ico = fs::read("packaging/icon/event-timer.ico").expect("packaging/icon/event-timer.ico");
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("event-timer.res");
    fs::write(&out, build_res(&ico)).unwrap();
    if windows_msvc {
        println!("cargo:rustc-link-arg-bins={}", out.display());
    }
}
