use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=resources/MicroNoise.rc");
    println!("cargo:rerun-if-changed=resources/MicroNoise.manifest");
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-env-changed=MICRONOISE_RC");

    let resource = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("MicroNoise.res");
    let rc = env::var_os("MICRONOISE_RC")
        .map(PathBuf::from)
        .or_else(find_resource_compiler)
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    let status = Command::new(&rc)
        .current_dir("resources")
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg("MicroNoise.rc")
        .status()
        .unwrap_or_else(|err| panic!("Cannot start {}: {err}", rc.display()));
    assert!(status.success(), "Windows resource compilation failed");

    println!("cargo:rustc-link-arg-bin=MicroNoise={}", resource.display());
    println!("cargo:rustc-link-arg-bin=MicroNoise=/MANIFEST:NO");
    println!("cargo:rustc-link-arg-bin=MicroNoise=/ENTRY:mainCRTStartup");
    println!("cargo:rustc-link-arg-bin=MicroNoise=/SUBSYSTEM:WINDOWS,6.01");
}

fn find_resource_compiler() -> Option<PathBuf> {
    let kits = env::var_os("WindowsSdkDir")
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("ProgramFiles(x86)")
                .map(|path| PathBuf::from(path).join("Windows Kits/10"))
                .filter(|path| path.is_dir())
        })
        .or_else(sdk_registry_path)?
        .join("bin");
    std::fs::read_dir(kits)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let version = entry
                .file_name()
                .to_str()?
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let path = entry.path().join("x64/rc.exe");
            path.is_file().then_some((version, path))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, path)| path)
}

fn sdk_registry_path() -> Option<PathBuf> {
    let output = Command::new("reg.exe")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots",
            "/v",
            "KitsRoot10",
            "/reg:32",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.split_once("REG_SZ"))
        .map(|(_, value)| PathBuf::from(value.trim()))
}
