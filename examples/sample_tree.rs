//! Creates made-up folder trees for the demo, for benchmarks and for trying
//! whatgrew without scanning anything of your own.
//!
//! ```text
//! cargo run --release --example sample_tree -- home DIR      a small home folder
//! cargo run --release --example sample_tree -- week DIR      one week later
//! cargo run --release --example sample_tree -- files DIR N   N small files
//! ```
//!
//! The same command always creates the same tree. `home` and `week` together
//! need about 7 GiB, most of it allocated without being written on Windows.

use std::fs::{self, File};
use std::io::{self, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["home", dir] => new_folder(dir).and_then(|dir| home(&dir)),
        ["week", dir] => week(Path::new(dir)),
        ["files", dir, count] => match count.parse() {
            Ok(count) => new_folder(dir).and_then(|dir| files(&dir, count)),
            Err(_) => Err(io::Error::other(format!("'{count}' is not a number"))),
        },
        _ => Err(io::Error::other("usage: sample_tree home DIR | week DIR | files DIR N")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sample_tree: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Refuses to mix the sample with existing files.
fn new_folder(dir: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    if fs::read_dir(dir)?.next().is_some() {
        return Err(io::Error::other(format!("{dir} is not empty")));
    }
    Ok(dir.into())
}

/// A developer's home folder.
fn home(dir: &Path) -> io::Result<()> {
    let mut random = Random(1);
    write(dir, "AppData/Local/Docker/wsl/disk/docker_data.vhdx", 1900 * MIB)?;
    write(dir, "Downloads/ubuntu-26.04-desktop-amd64.iso", 900 * MIB)?;
    write(dir, "Videos/holiday.mp4", 420 * MIB)?;
    write(dir, "projects/api/server.log", 600 * KIB)?;
    many(dir, "projects/api/src", 0..60, 24 * KIB, &mut random)?;
    many(dir, "projects/api/target/debug/deps", 0..150, 900 * KIB, &mut random)?;
    many(dir, "projects/shop/src", 0..80, 20 * KIB, &mut random)?;
    many(dir, "Pictures/2025", 0..120, 4 * MIB, &mut random)?;
    let cache = "AppData/Local/Google/Chrome/User Data/Default/Cache/Cache_Data";
    many(dir, cache, 0..300, 500 * KIB, &mut random)
}

/// What a week of work does to it.
fn week(dir: &Path) -> io::Result<()> {
    if !dir.join("projects/shop/src").is_dir() {
        return Err(io::Error::other("run 'home' on this folder first"));
    }
    let mut random = Random(2);
    write(dir, "AppData/Local/Docker/wsl/disk/docker_data.vhdx", 3300 * MIB)?;
    write(dir, "projects/api/server.log", 210 * MIB)?;
    many(dir, "projects/api/target/debug/deps", 150..410, 1800 * KIB, &mut random)?;
    for package in 0..220 {
        let package = format!("projects/shop/node_modules/package-{package:03}/dist");
        many(dir, &package, 0..12, 160 * KIB, &mut random)?;
    }
    let cache = "AppData/Local/Google/Chrome/User Data/Default/Cache/Cache_Data";
    many(dir, cache, 300..700, 500 * KIB, &mut random)?;
    fs::remove_file(dir.join("Downloads/ubuntu-26.04-desktop-amd64.iso"))?;
    fs::create_dir_all(dir.join("Archive"))?;
    fs::rename(dir.join("Pictures/2025"), dir.join("Archive/2025"))
}

/// Many small files in folders of different size and depth.
fn files(dir: &Path, count: u64) -> io::Result<()> {
    let mut random = Random(3);
    let mut folders = vec![PathBuf::new()];
    for i in 0..count {
        // Twelve files per folder on average, most of them near the last ones.
        if random.below(12) == 0 {
            let near = random.below(folders.len().min(200) as u64) as usize;
            let parent = &folders[folders.len() - 1 - near];
            let depth = parent.components().count();
            let parent = if depth < 12 { parent.clone() } else { PathBuf::new() };
            let folder = parent.join(format!("folder-{}", folders.len()));
            fs::create_dir(dir.join(&folder))?;
            folders.push(folder);
        }
        let near = random.below(folders.len().min(8) as u64) as usize;
        let folder = &folders[folders.len() - 1 - near];
        let size = random.below(16 * KIB);
        File::create(dir.join(folder).join(format!("file-{i}.dat")))?.set_len(size)?;
    }
    println!("{count} files in {} folders", folders.len());
    Ok(())
}

/// Numbered files of up to `largest` bytes.
fn many(
    dir: &Path,
    folder: &str,
    numbers: Range<u64>,
    largest: u64,
    random: &mut Random,
) -> io::Result<()> {
    for i in numbers {
        let size = largest / 4 + random.below(largest - largest / 4);
        write(dir, &format!("{folder}/{i:03}.dat"), size)?;
    }
    Ok(())
}

/// A file that really occupies `size` bytes.
fn write(dir: &Path, path: &str, size: u64) -> io::Result<()> {
    let path = dir.join(path);
    fs::create_dir_all(path.parent().unwrap_or(dir))?;
    let mut file = File::create(path)?;
    if cfg!(windows) {
        // NTFS allocates the space right away.
        return file.set_len(size);
    }
    let block = [0x5A; 64 * KIB as usize];
    let mut left = size;
    while left > 0 {
        let n = left.min(block.len() as u64);
        file.write_all(&block[..n as usize])?;
        left -= n;
    }
    file.sync_all()
}

/// A small generator (xorshift), so that every run creates the same tree.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % limit
    }
}
