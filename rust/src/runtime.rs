use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const LIBRARIES: &[(&str, &[u8])] = &[
    (
        "libportaudio64bit.dll",
        include_bytes!("../runtime/libportaudio64bit.dll"),
    ),
    (
        "libspeexdsp.dll",
        include_bytes!("../runtime/libspeexdsp.dll"),
    ),
    (
        "micronoise_rnnoise122.dll",
        include_bytes!("../runtime/micronoise_rnnoise122.dll"),
    ),
];

static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();

pub fn prepare() -> io::Result<()> {
    if DIRECTORY.get().is_some() {
        return Ok(());
    }
    let local = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is unavailable"))?;
    // The hash only names the cache. Each library is checked byte for byte before it is used.
    let fingerprint = LIBRARIES
        .iter()
        .flat_map(|(_, bytes)| bytes.iter())
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
    let directory = local
        .join("MicroNoise-Rust")
        .join("runtime")
        .join(format!("{fingerprint:016x}"));
    fs::create_dir_all(&directory)?;
    for &(name, bytes) in LIBRARIES {
        let path = directory.join(name);
        install_library(&path, bytes)
            .map_err(|err| io::Error::new(err.kind(), format!("{}: {err}", path.display())))?;
    }
    let _ = DIRECTORY.set(directory);
    Ok(())
}

pub fn library_path(name: &str) -> PathBuf {
    assert!(LIBRARIES.iter().any(|&(library, _)| library == name));
    DIRECTORY
        .get()
        .expect("embedded runtime is prepared")
        .join(name)
}

fn matches_library(path: &Path, bytes: &[u8]) -> bool {
    // Avoid reading an arbitrarily large file from a broken cache.
    fs::metadata(path).is_ok_and(|metadata| metadata.len() == bytes.len() as u64)
        && fs::read(path).is_ok_and(|contents| contents == bytes)
}

fn install_library(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if matches_library(path, bytes) {
        return Ok(());
    }
    let (temporary, mut file) = new_temporary_file(path)?;
    let written = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let installed = written.and_then(|_| fs::rename(&temporary, path));
    if installed.is_err() {
        let _ = fs::remove_file(temporary);
    }
    if matches_library(path, bytes) {
        return Ok(());
    }
    installed.and(Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "embedded library verification failed",
    )))
}

fn new_temporary_file(path: &Path) -> io::Result<(PathBuf, File)> {
    for index in 0..64 {
        let temporary = path.with_extension(format!("{}.{}.tmp", std::process::id(), index));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => return Ok((temporary, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free temporary library path",
    ))
}
