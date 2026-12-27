use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let has = |arg: &str| args.iter().any(|s| s == arg);
    assert!(env::var_os("ProgramData").is_some());
    assert!(!args.iter().any(|arg| arg.contains(r"\\?\")));
    if has("-t") {
        assert!(args.windows(2).any(|pair| pair == ["-N", ""]));
        assert!(args.windows(2).any(|pair| pair == ["-f", "id_ed25519"]));
        if Path::new("../../fail-keygen").exists() {
            eprintln!("Couldn't find ProgramData environment variable: private-diagnostic");
            std::process::exit(1);
        }
        fs::write("id_ed25519", "fixture").unwrap();
        fs::write("id_ed25519.pub", "fixture").unwrap();
    } else if has("-machine") {
        assert!(has("tcg") && has("name=opt/yeti/key,file=id_ed25519.pub"));
        assert!(has("virtio-blk-pci,drive=store,serial=yeti-store"));
        assert!(has("virtio-blk-pci,drive=data,serial=yeti-data"));
        assert!(
            args.iter()
                .any(|arg| arg.contains("restrict=on,hostfwd=tcp:127.0.0.1:"))
        );
        assert!(
            args.iter()
                .any(|arg| arg.ends_with("format=raw,if=none,id=store,readonly=on"))
        );
        let new = args.iter().any(|arg| arg.contains("yeti.initialize=1"));
        assert_eq!(new, !Path::new("initialized").exists());
        let arg = |flag| &args[args.iter().position(|s| s == flag).unwrap() + 1];
        fs::write("resources", format!("{} {}", arg("-smp"), arg("-m"))).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        fs::write("child-address", listener.local_addr().unwrap().to_string()).unwrap();
        let mut boots = OpenOptions::new()
            .append(true)
            .create(true)
            .open("boots")
            .unwrap();
        writeln!(boots, "{}", if new { "new" } else { "reuse" }).unwrap();
        let key = if Path::new("change-key").exists() {
            "B"
        } else {
            "A"
        };
        let body = if Path::new("../../fail-boot").exists() {
            "X".repeat(68)
        } else {
            format!("AAAAC3NzaC1lZDI1NTE5AAAAI{}", key.repeat(43))
        };
        fs::write(
            "serial.log",
            format!("YETI_HOST_KEY=ssh-ed25519 {body}\r\n"),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(25);
        while !Path::new("stop").exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        if Path::new("disconnect").exists() {
            std::thread::sleep(Duration::from_secs(6));
        }
        let _ = fs::remove_file("stop");
    } else {
        assert!(has("-F") && has("none") && has("StrictHostKeyChecking=yes"));
        assert!(has("IdentityAgent=none") && has("PreferredAuthentications=publickey"));
        assert!(has("-T") && has("-a") && has("-x") && has("ClearAllForwardings=yes"));
        assert!(args.windows(2).any(|pair| pair == ["-e", "none"]));
        assert_eq!(args.last().unwrap(), "root@127.0.0.1");
        assert!(
            fs::read_to_string("known_hosts")
                .unwrap()
                .starts_with("yeti ssh-ed25519 ")
        );
        match io::read_to_string(io::stdin()).unwrap().as_str() {
            "{\"op\":\"ping\"}\n" => fs::write("initialized", []).unwrap(),
            "{\"op\":\"shutdown\"}\n" => {
                if Path::new("deny").exists() {
                    eprintln!("Permission denied (publickey). private-diagnostic");
                    std::process::exit(255);
                }
                fs::write("stop", []).unwrap();
                if Path::new("disconnect").exists() {
                    std::process::exit(255);
                }
            }
            _ => panic!("unexpected operation"),
        }
        println!("{{\"ok\":true}}");
    }
}
