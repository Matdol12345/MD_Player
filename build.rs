// 실행 파일에 아이콘/버전 정보를 넣고, libmpv-2.dll 을 "지연 로드"로 연결한다

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/MD_Player.ico");
    println!("cargo:rerun-if-env-changed=MD_NO_DELAYLOAD");

    let target_windows = std::env::var("CARGO_CFG_TARGET_OS").map(|v| v == "windows").unwrap_or(false);
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").map(|v| v == "msvc").unwrap_or(false);
    if !target_windows {
        return;
    }

    // 아이콘, 버전 정보(파일 속성 > 자세히)
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/MD_Player.ico");
    res.set("ProductName", "MD_Player");
    res.set("FileDescription", "MD_Player video player");
    res.set("InternalName", "MD_Player");
    res.set("OriginalFilename", "MD_Player.exe");
    if let Err(e) = res.compile() {
        println!("cargo:warning=아이콘/버전 정보를 넣지 못했습니다(rc.exe 필요): {e}");
    }

    if msvc && std::env::var("MD_NO_DELAYLOAD").map(|v| v != "1").unwrap_or(true) {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:libmpv-2.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}
