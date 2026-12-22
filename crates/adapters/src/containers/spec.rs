//! What a step container is, and the request that makes it.

use super::{ContainerError, ImageId, label};
use domain::types::{AttemptId, Network, TicketId};

/// The unprivileged user and group every step runs as.
pub const STEP_USER: u32 = 1000;
pub const STEP_GROUP: u32 = 1000;
/// The most processes one step may have at once.
const PROCESS_LIMIT: u32 = 4096;
/// The engine's own lower bound for a memory limit.
const LEAST_MEMORY: u64 = 6 * 1024 * 1024;

fn no(why: &str) -> ContainerError {
    ContainerError::NotAllowed(why.to_string())
}

/// A folder below the data root: relative, with no way up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubPath(String);

impl SubPath {
    pub fn parse(text: &str) -> Result<SubPath, ContainerError> {
        let plain = !text.contains(['\\', '\0', ':'])
            && text.split('/').all(|p| !matches!(p, "" | "." | ".."));
        if plain {
            Ok(SubPath(text.to_string()))
        } else {
            Err(no(
                "a folder to hand to the step is outside the data folder",
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where the data root is, as the engine knows it (ADR 0003).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataRoot {
    /// The name of the data volume.
    Volume(String),
    /// The folder on the computer, when the data root is a bind mount.
    HostFolder(String),
}

impl DataRoot {
    pub(super) fn check(&self) -> Result<(), ContainerError> {
        let ok = match self {
            DataRoot::Volume(name) => {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
            }
            // A path of the computer: `/srv/data`, or `C:\data` where the engine is Windows'.
            DataRoot::HostFolder(folder) => {
                (folder.starts_with('/') && folder.len() > 1)
                    || folder.get(1..3).is_some_and(|s| s == ":\\" || s == ":/")
            }
        };
        if ok {
            Ok(())
        } else {
            Err(no("the data folder is not named properly"))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    pub from: SubPath,
    /// The absolute path inside the step container.
    pub to: String,
    pub read_only: bool,
}

/// Which attempt a container belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub attempt: AttemptId,
    pub ticket: Option<TicketId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerSpec {
    pub image: ImageId,
    pub owner: Owner,
    /// The program and its arguments; the image's own entry point is not used.
    pub command: Vec<String>,
    pub env: Vec<(String, String)>,
    pub folder: String,
    pub memory_bytes: u64,
    /// Thousandths of a processor.
    pub cpu_millis: u32,
    pub network: Network,
    /// A private network with no way out, on which this container reaches a relay and
    /// nothing else ([`super::Relayed::network`]). Only with `network` none.
    pub behind: Option<String>,
    pub mounts: Vec<Mount>,
}

fn mount(data: &DataRoot, mount: &Mount) -> Result<serde_json::Value, ContainerError> {
    let inside = mount.to.strip_prefix('/').map(SubPath::parse);
    if !matches!(inside, Some(Ok(_))) {
        return Err(no("a folder inside the step is not named properly"));
    }
    Ok(match data {
        DataRoot::Volume(name) => serde_json::json!({
            "Type": "volume", "Source": name, "Target": mount.to, "ReadOnly": mount.read_only,
            "VolumeOptions": { "NoCopy": true, "Subpath": mount.from.as_str() },
        }),
        DataRoot::HostFolder(folder) => serde_json::json!({
            "Type": "bind", "Target": mount.to, "ReadOnly": mount.read_only,
            "Source": format!("{}/{}", folder.trim_end_matches(['/', '\\']), mount.from.as_str()),
        }),
    })
}

impl ContainerSpec {
    fn check(&self) -> Result<(), ContainerError> {
        if self.command.first().is_none_or(String::is_empty) {
            return Err(no("there is no command to run"));
        }
        if self.memory_bytes < LEAST_MEMORY || self.cpu_millis == 0 {
            return Err(no("the step has no usable memory or processor limit"));
        }
        let bad_env = |(name, value): &(String, String)| {
            name.is_empty() || name.contains(['=', '\0']) || value.contains('\0')
        };
        if self.env.iter().any(bad_env) {
            return Err(no("a setting for the step is not named properly"));
        }
        if self.behind.is_some() && self.network != Network::None {
            return Err(no("a step with an open network has no relay"));
        }
        Ok(())
    }

    /// The body of the create call for a container with a terminal that can be typed into.
    pub(super) fn terminal_request(
        &self,
        data: &DataRoot,
        instance: &str,
    ) -> Result<Vec<u8>, ContainerError> {
        let mut body: serde_json::Value = serde_json::from_slice(&self.request(data, instance)?)
            .map_err(|_| no("the request for the step could not be built"))?;
        for on in ["Tty", "OpenStdin", "StdinOnce"] {
            body[on] = true.into();
        }
        for on in ["AttachStdin", "AttachStdout", "AttachStderr"] {
            body[on] = true.into();
        }
        // Rows and columns: wide, so that a long link is not broken over lines.
        body["HostConfig"]["ConsoleSize"] = serde_json::json!([50, 1000]);
        Ok(body.to_string().into_bytes())
    }

    /// The body of the create call.
    pub(super) fn request(
        &self,
        data: &DataRoot,
        instance: &str,
    ) -> Result<Vec<u8>, ContainerError> {
        self.check()?;
        let mounts: Vec<_> = self
            .mounts
            .iter()
            .map(|m| mount(data, m))
            .collect::<Result<_, _>>()?;
        let mut labels = serde_json::Map::new();
        labels.insert(label("instance"), instance.into());
        labels.insert(label("attempt"), self.owner.attempt.to_string().into());
        if let Some(ticket) = &self.owner.ticket {
            labels.insert(label("ticket"), ticket.to_string().into());
        }
        let env: Vec<String> = self.env.iter().map(|(n, v)| format!("{n}={v}")).collect();
        let network = match (&self.behind, self.network) {
            (Some(private), _) => private,
            (None, Network::None) => "none",
            (None, Network::Open) => "bridge",
        };
        let body = serde_json::json!({
            "Image": self.image.as_str(),
            "Entrypoint": &self.command[..1],
            "Cmd": &self.command[1..],
            "Env": env,
            "User": format!("{STEP_USER}:{STEP_GROUP}"),
            "WorkingDir": self.folder,
            "Labels": labels,
            "Tty": false,
            "OpenStdin": false,
            "HostConfig": {
                "Memory": self.memory_bytes,
                // The same as the memory limit: no swap on top of it.
                "MemorySwap": self.memory_bytes,
                "NanoCpus": u64::from(self.cpu_millis) * 1_000_000,
                "PidsLimit": PROCESS_LIMIT,
                "Privileged": false,
                "CapDrop": ["ALL"],
                "SecurityOpt": ["no-new-privileges"],
                "NetworkMode": network,
                "Mounts": mounts,
                "AutoRemove": false,
                "Init": true,
                // The log call needs this kind of log; the size bounds the disk it takes.
                "LogConfig": { "Type": "json-file",
                               "Config": { "max-size": "50m", "max-file": "2" } },
            },
        });
        Ok(body.to_string().into_bytes())
    }
}
