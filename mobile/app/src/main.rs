#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var_os("SORA_MOBILE_DATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            #[cfg(target_os = "ios")]
            return std::path::PathBuf::from(std::env::var_os("HOME").expect("iOS sandbox"))
                .join("Library/Application Support/Sora");
            #[cfg(not(target_os = "ios"))]
            return std::env::temp_dir().join("sora-mobile-preview");
        });
    sora_mobile::run(path)
}
