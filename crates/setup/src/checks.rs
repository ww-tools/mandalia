//! The system check. `measure` looks at the machine; `preflight` turns what
//! it found into checks and changes nothing.

use crate::deps::DependencyTable;
use crate::host::{Host, SysInfo, System, name_collisions};
use crate::model::{Answers, Check, Verdict};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Network {
    /// Reached. The skew is this machine's clock minus the server's, in seconds.
    Reached {
        skew_seconds: Option<i64>,
    },
    Failed {
        reason: String,
    },
}

#[derive(Clone, Debug)]
pub struct Measured {
    pub info: SysInfo,
    pub path_dirs: Vec<PathBuf>,
    pub existing_install: bool,
    pub port_free: bool,
    pub next_free_port: Option<u16>,
    pub network: Network,
}

pub(crate) fn port_is_free(host: &Host, listen: &str) -> bool {
    host.machine().port_free(listen)
}

pub(crate) fn measure(host: &Host, answers: &Answers, table: &DependencyTable) -> Measured {
    let machine = host.machine();
    let listen = &answers.instance.listen;
    let port_free = machine.port_free(listen);
    Measured {
        info: machine.sysinfo(&host.install_dir),
        path_dirs: machine.path_dirs(),
        existing_install: host.installed(),
        port_free,
        next_free_port: if port_free {
            None
        } else {
            machine.next_free_port(listen)
        },
        network: machine.reach(&table.network_url),
    }
}

fn host_of(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or(url)
}

fn amount(id: &str, title: &str, have: Option<u64>, min: u64, want: u64, what: &str) -> Check {
    match have {
        None => Check::new(id, title, Verdict::Info, "Not measured on this platform."),
        Some(have) if have < min => Check::new(
            id,
            title,
            Verdict::Fail,
            format!("{have} MB {what}; at least {min} MB is needed."),
        )
        .fix("Add more, or free some up, then check again."),
        Some(have) if have < want => Check::new(
            id,
            title,
            Verdict::Warn,
            format!("{have} MB {what}. It will work, but {want} MB is recommended."),
        ),
        Some(have) => Check::new(id, title, Verdict::Pass, format!("{have} MB {what}.")),
    }
}

fn platform_check(host: &Host, info: &SysInfo) -> Check {
    let platform = format!("{} ({})", info.os, std::env::consts::ARCH);
    let supported_arch = matches!(std::env::consts::ARCH, "x86_64" | "aarch64");
    let plat = |verdict, detail: String| Check::new("platform", "Platform", verdict, detail);
    if host.sandbox {
        plat(
            Verdict::Info,
            format!("{platform}. This is a test root, so the platform is not checked."),
        )
    } else if !supported_arch {
        plat(
            Verdict::Fail,
            format!("{platform}. This version is built for 64-bit x86 and ARM computers."),
        )
        .fix("Run setup on a 64-bit computer.")
    } else if host.machine().system() != System::Windows {
        plat(Verdict::Pass, format!("{platform}."))
    } else if info.build == 0 {
        plat(
            Verdict::Warn,
            "The Windows version could not be read.".to_string(),
        )
    } else if info.build < 19045 {
        plat(
            Verdict::Fail,
            format!(
                "{platform}, build {}. Build 19045 (Windows 10 22H2) or later is needed.",
                info.build
            ),
        )
        .fix("Update Windows, then run setup again.")
    } else {
        plat(Verdict::Pass, format!("{platform}, build {}.", info.build))
    }
}

fn name_check(host: &Host, measured: &Measured) -> Check {
    let collisions = name_collisions(host, &measured.path_dirs, &host.install_dir);
    if collisions.is_empty() {
        return Check::new(
            "name",
            "Another program named mandalia",
            Verdict::Pass,
            "None on your PATH.",
        );
    }
    let list: Vec<String> = collisions.iter().map(|p| p.display().to_string()).collect();
    Check::new(
        "name",
        "Another program named mandalia",
        Verdict::Fail,
        format!(
            "Found {}. Typing mandalia would start that program, not this one.",
            list.join(", ")
        ),
    )
    .fix("Remove or rename it, or take its folder off your PATH, then check again.")
}

fn port_check(answers: &Answers, measured: &Measured) -> Check {
    if measured.port_free {
        return Check::new(
            "port",
            "Port",
            Verdict::Pass,
            format!("{} is free.", answers.instance.listen),
        );
    }
    let hint = match measured.next_free_port {
        Some(port) => format!("Port {port} is free."),
        None => "No free port was found nearby.".to_string(),
    };
    Check::new(
        "port",
        "Port",
        Verdict::Warn,
        format!(
            "{} is in use by another program. {hint}",
            answers.instance.listen
        ),
    )
    .fix("Choose another port on the Instance page.")
}

fn virtualisation_check(info: &SysInfo) -> Check {
    let title = "Virtualisation";
    match (info.hypervisor, info.firmware_virtualisation) {
        (Some(true), _) | (_, Some(true)) => Check::new("virtualisation", title, Verdict::Pass, "On."),
        (Some(false), Some(false)) => Check::new(
            "virtualisation",
            title,
            Verdict::Fail,
            "Off. A container engine cannot run without it.",
        )
        .fix("Turn on Intel VT-x or AMD-V (SVM) in the computer's firmware (BIOS or UEFI) settings. Setup cannot change that setting for you."),
        (None, _) | (_, None) => Check::new(
            "virtualisation",
            title,
            Verdict::Info,
            "Not measured on this platform.",
        ),
    }
}

fn network_checks(table: &DependencyTable, measured: &Measured) -> Vec<Check> {
    let target = host_of(&table.network_url);
    match &measured.network {
        Network::Reached { skew_seconds } => {
            let clock = match skew_seconds {
                Some(skew) if skew.abs() > 300 => Check::new(
                    "clock",
                    "Clock",
                    Verdict::Fail,
                    format!("This computer's clock is off by {} seconds. Logins and secure connections will fail.", skew.abs()),
                )
                .fix("Set the date and time to update automatically, then check again."),
                Some(_) => Check::new("clock", "Clock", Verdict::Pass, "Correct."),
                None => Check::new("clock", "Clock", Verdict::Info, "Could not be compared."),
            };
            vec![
                Check::new("network", "Network", Verdict::Pass, format!("Reached {target}.")),
                clock,
            ]
        }
        Network::Failed { reason } => vec![Check::new(
            "network",
            "Network",
            Verdict::Warn,
            format!("Could not reach {target} ({reason}). Setup can finish, but it cannot test a credential or download a dependency without a network."),
        )
        .fix("Check the connection. A proxy is not supported in this version.")],
    }
}

/// Every check in the system check, from what was measured.
pub fn preflight(
    host: &Host,
    answers: &Answers,
    table: &DependencyTable,
    measured: &Measured,
) -> Vec<Check> {
    let info = &measured.info;
    let mut checks = vec![
        platform_check(host, info),
        name_check(host, measured),
        // The same words whether or not there is an install, so the saved
        // progress and the report do not depend on what ran before.
        Check::new(
            "existing",
            "Earlier install",
            Verdict::Info,
            format!(
                "If mandalia is installed in {} already, setup updates it and keeps its data. Nothing is overwritten without being shown first.",
                host.install_dir.display()
            ),
        ),
        port_check(answers, measured),
        amount(
            "disk",
            "Free disk space",
            info.free_disk_mb,
            table.min_disk_mb,
            table.want_disk_mb,
            "free",
        ),
        amount(
            "memory",
            "Memory",
            info.memory_mb,
            table.min_memory_mb,
            table.want_memory_mb,
            "of memory",
        ),
        virtualisation_check(info),
    ];
    checks.extend(network_checks(table, measured));
    checks
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn measured() -> Measured {
        Measured {
            info: SysInfo {
                os: "Test OS".to_string(),
                build: 26000,
                memory_mb: Some(16000),
                free_disk_mb: Some(100_000),
                hypervisor: Some(true),
                firmware_virtualisation: Some(false),
            },
            path_dirs: Vec::new(),
            existing_install: false,
            port_free: true,
            next_free_port: None,
            network: Network::Reached {
                skew_seconds: Some(2),
            },
        }
    }

    fn verdict(checks: &[Check], id: &str) -> Verdict {
        checks.iter().find(|c| c.id == id).unwrap().verdict
    }

    fn run(m: &Measured) -> Vec<Check> {
        let host = Host::sandbox(Path::new("nowhere"));
        let table = DependencyTable::load().unwrap();
        preflight(&host, &Answers::default(), &table, m)
    }

    #[test]
    fn a_healthy_machine_has_no_failures() {
        let checks = run(&measured());
        assert!(
            checks.iter().all(|c| c.verdict != Verdict::Fail),
            "{checks:?}"
        );
        assert_eq!(verdict(&checks, "virtualisation"), Verdict::Pass);
    }

    #[test]
    fn too_little_memory_or_disk_fails_and_says_the_numbers() {
        let mut m = measured();
        m.info.memory_mb = Some(2000);
        m.info.free_disk_mb = Some(15_000);
        let checks = run(&m);
        assert_eq!(verdict(&checks, "memory"), Verdict::Fail);
        assert_eq!(verdict(&checks, "disk"), Verdict::Warn);
        assert!(checks.iter().any(|c| c.detail.contains("2000 MB")));
    }

    #[test]
    fn virtualisation_off_is_a_failure_setup_cannot_fix() {
        let mut m = measured();
        m.info.hypervisor = Some(false);
        let checks = run(&m);
        assert_eq!(verdict(&checks, "virtualisation"), Verdict::Fail);
        let check = checks.iter().find(|c| c.id == "virtualisation").unwrap();
        assert!(check.fix.contains("firmware"));
    }

    #[test]
    fn a_wrong_clock_fails_and_no_network_only_warns() {
        let mut m = measured();
        m.network = Network::Reached {
            skew_seconds: Some(-4000),
        };
        assert_eq!(verdict(&run(&m), "clock"), Verdict::Fail);
        m.network = Network::Failed {
            reason: "Dns Failed".to_string(),
        };
        assert_eq!(verdict(&run(&m), "network"), Verdict::Warn);
    }

    #[test]
    fn a_taken_port_warns_and_names_a_free_one() {
        let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let listen = holder.local_addr().unwrap().to_string();
        let host = Host::sandbox(Path::new("nowhere"));
        assert!(!port_is_free(&host, &listen));
        assert!(host.machine().next_free_port(&listen).is_some());
        let mut m = measured();
        m.port_free = false;
        m.next_free_port = Some(7701);
        let checks = run(&m);
        assert_eq!(verdict(&checks, "port"), Verdict::Warn);
        assert!(checks.iter().any(|c| c.detail.contains("7701")));
    }
}
