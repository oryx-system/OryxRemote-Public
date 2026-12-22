fn main() {
    // 아이콘·매니페스트는 이 패키지 폴더 밖에 있어 바뀌어도 다시 빌드되지 않는다. 바뀌면 다시 넣게 한다.
    println!("cargo:rerun-if-changed=../../res/icon.ico");
    println!("cargo:rerun-if-changed=../../res/manifest.xml");
    println!("cargo:rerun-if-changed=Cargo.toml");
    #[cfg(windows)]
    {
        use std::io::Write;
        let mut res = winres::WindowsResource::new();
        res.set_icon("../../res/icon.ico")
            .set_language(winapi::um::winnt::MAKELANGID(
                winapi::um::winnt::LANG_ENGLISH,
                winapi::um::winnt::SUBLANG_ENGLISH_US,
            ))
            .set_manifest_file("../../res/manifest.xml");
        match res.compile() {
            Err(e) => {
                write!(std::io::stderr(), "{}", e).unwrap();
                std::process::exit(1);
            }
            Ok(_) => {}
        }
    }
}
