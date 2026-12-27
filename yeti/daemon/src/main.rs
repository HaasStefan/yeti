#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    yeti_daemon::d_01_service::run()
}

#[cfg(not(target_os = "linux"))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("yetid requires Linux")
}
