#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    for (key, _) in std::env::vars_os() {
        unsafe { std::env::remove_var(key) };
    }
    unsafe { std::env::set_var("PATH", "/run/current-system/sw/bin:/bin") };
    yeti_exchange::serve()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("yeti-guest requires Linux.");
    std::process::exit(1);
}
