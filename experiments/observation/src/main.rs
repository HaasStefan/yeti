use std::{
    env,
    ffi::CStr,
    fs::{self, File},
    io::{self, Read, Write},
    os::{fd::FromRawFd, unix::fs::FileExt, unix::process::CommandExt},
    process::{Command, Stdio},
    time::Instant,
};

use aya::{
    Ebpf,
    maps::{Array, RingBuf},
    programs::{ProgramError, TracePoint},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
static PATHS: [&CStr; 2] = [
    c"/var/lib/yeti/obs_01/base/edit",
    c"/var/lib/yeti/obs_01/view/edit",
];
const FLAGS: i32 = libc::O_RDWR | libc::O_CLOEXEC;

fn workload() -> Result<()> {
    assert_eq!(unsafe { libc::getuid() }, 1001);
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    for path in PATHS {
        output.write_all(&(path.as_ptr() as u64).to_ne_bytes())?;
    }
    output.flush()?;
    let mut pairs = [0];
    input.read_exact(&mut pairs)?;
    assert!(matches!(pairs[0], 32 | 128));
    let start = Instant::now();
    for pair in 1..=pairs[0] {
        let denied = unsafe { libc::openat(libc::AT_FDCWD, PATHS[0].as_ptr(), FLAGS) };
        assert_eq!(denied, -1);
        assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::EROFS));
        let fd = unsafe { libc::openat(libc::AT_FDCWD, PATHS[1].as_ptr(), FLAGS) };
        assert!(fd >= 0, "merged openat: {}", io::Error::last_os_error());
        let file = unsafe { File::from_raw_fd(fd) };
        let mut bytes = [0; 8];
        file.read_exact_at(&mut bytes, 0)?;
        assert_eq!(&bytes, b"original");
        if pair == pairs[0] {
            file.write_all_at(b"modified", 0)?;
        }
    }
    output.write_all(&(start.elapsed().as_nanos() as u64).to_ne_bytes())?;
    output.flush()?;
    input.read_exact(&mut [0])?;
    Ok(())
}

fn attach(mode: &str, target: [u64; 3]) -> Result<Option<Ebpf>> {
    if mode == "off" {
        return Ok(None);
    }
    let mut bpf = Ebpf::load_file("/etc/obs_01.o")?;
    Array::<_, [u64; 3]>::try_from(bpf.map_mut("TARGET").unwrap())?.set(0, target, 0)?;
    for hook in ["enter", "exit"] {
        let program: &mut TracePoint = bpf
            .program_mut(&format!("obs_01_{hook}"))
            .unwrap()
            .try_into()?;
        program.load()?;
        match program.attach("syscalls", &format!("sys_{hook}_openat")) {
            Err(ProgramError::SyscallError(error))
                if mode == "unavailable"
                    && error.call == "perf_event_open_trace_point"
                    && error.io_error.raw_os_error() == Some(libc::EPERM) =>
            {
                println!("obs_01 tracing=unavailable perf_event_open=EPERM");
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
            Ok(_) => assert_ne!(mode, "unavailable", "attachment was not denied"),
        }
    }
    Ok(Some(bpf))
}

fn check(bpf: &Ebpf, thread: u64, expected: u64, loss: bool) -> Result<()> {
    let mut ring = RingBuf::try_from(bpf.map("EVENTS").unwrap())?;
    let mut received = 0;
    while let Some(event) = ring.next() {
        assert_eq!(event.len(), 40);
        let [id, uid, label, flags, result] = std::array::from_fn(|i| {
            u64::from_ne_bytes(event[8 * i..8 * (i + 1)].try_into().unwrap())
        });
        assert_eq!(
            [id, uid, label, flags],
            [thread, 1001, received % 2, FLAGS as u64]
        );
        let ret = result as i64;
        if label == 0 {
            assert_eq!(ret, -i64::from(libc::EROFS));
        } else {
            assert!(ret >= 0);
        }
        if received < 2 {
            let path = PATHS[label as usize].to_str()?;
            println!(
                "obs_01 tid={} uid={uid} path={path} flags={flags:#x} ret={ret}",
                id as u32
            );
        }
        received += 1;
    }
    let dropped = Array::<_, u64>::try_from(bpf.map("DROPS").unwrap())?.get(&0, 0)?;
    println!("obs_01 expected={expected} delivered={received} dropped={dropped}");
    assert!(received >= 2);
    assert_eq!(received + dropped, expected);
    assert_eq!(dropped > 0, loss);
    Ok(())
}

fn word(input: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0; 8];
    input.read_exact(&mut bytes)?;
    Ok(u64::from_ne_bytes(bytes))
}

fn main() -> Result<()> {
    assert!(
        fs::read_to_string("/proc/cmdline")?
            .split_whitespace()
            .any(|s| s == "yeti.obs_01=1")
    );
    assert!(
        Command::new("systemd-detect-virt")
            .args(["--vm", "--quiet"])
            .status()?
            .success()
    );
    let mode = env::args().nth(1).ok_or("missing case")?;
    if mode == "workload" {
        return workload();
    }
    assert!(matches!(
        mode.as_str(),
        "off" | "on" | "unavailable" | "loss"
    ));
    assert_eq!(unsafe { libc::geteuid() }, 0);
    assert_eq!(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }, 4096);
    for field in fs::read_to_string("/proc/self/status")?.lines() {
        if field.starts_with("CapEff:") || field.starts_with("Seccomp:") {
            println!("obs_01 loader {field}");
        }
    }
    let pairs = if mode == "loss" { 128 } else { 32 };
    let mut child = Command::new(env::current_exe()?)
        .arg("workload")
        .uid(1001)
        .gid(100)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let id = u64::from(child.id());
    let input = child.stdin.as_mut().unwrap();
    let output = child.stdout.as_mut().unwrap();
    let thread = id << 32 | id;
    let bpf = attach(&mode, [thread, word(output)?, word(output)?])?;
    input.write_all(&[pairs])?;
    let elapsed = word(output)?;
    if let Some(bpf) = bpf {
        check(&bpf, thread, 2 * u64::from(pairs), mode == "loss")?;
    }
    input.write_all(&[1])?;
    assert!(child.wait()?.success());
    println!("obs_01 mode={mode} pairs={pairs} elapsed_ns={elapsed} base=EROFS merged=open");
    Ok(())
}
