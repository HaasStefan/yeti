fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto/ci.proto");
    let descriptors = protox::compile(["proto/ci.proto"], ["proto"])?;
    let mut generator = tonic_build::configure()
        .message_attribute(".", "#[derive(serde::Serialize, serde::Deserialize, Eq)]")
        .message_attribute(
            ".",
            "#[serde(rename_all = \"camelCase\", deny_unknown_fields)]",
        )
        .enum_attribute(".", "#[derive(serde::Serialize, serde::Deserialize)]")
        .enum_attribute("WorkerEvent.event", "#[derive(Eq)]")
        .enum_attribute("Control.command", "#[derive(Eq)]")
        .enum_attribute(".", "#[serde(rename_all = \"camelCase\")]")
        .field_attribute("Reservation.memory_mib", "#[serde(rename = \"memoryMiB\")]")
        .field_attribute("Capacity.memory_mib", "#[serde(rename = \"memoryMiB\")]")
        .field_attribute("Completion.peak_kib", "#[serde(rename = \"peakKiB\")]");
    for name in [
        "Scope",
        "Snapshot",
        "RunKey",
        "AttemptKey",
        "BlobRef",
        "CacheRef",
    ] {
        generator = generator.message_attribute(name, "#[derive(Hash, PartialOrd, Ord)]");
    }
    generator.compile_fds(descriptors)?;
    Ok(())
}
