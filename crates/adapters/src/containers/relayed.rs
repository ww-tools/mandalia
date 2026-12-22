//! A step that may reach its AI provider and nothing else (ADR 0012): a private network with
//! no way out, and a relay container on it and on an open one that passes connections only to
//! the named hosts. The step is put on the private network with [`ContainerSpec::behind`].
//! Both carry the labels of the attempt, so that whatever clears up containers finds them.

use super::{
    ContainerEngine, ContainerError, ContainerId, ContainerSpec, Created, ImageId, Method, Owner,
    Version, decode, encoded, label, unreadable, version,
};
use domain::names::PRODUCT;
use domain::types::{AttemptId, Network, TicketId};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::Duration;

/// The name of the relay on the private network.
const NAME: &str = "relay";
const PORT: u16 = 3128;
/// What the relay says once it takes connections.
const READY: &str = "relay: listening on";
/// The longest the relay may take to say so.
const START: Duration = Duration::from_secs(30);
/// The most of the relay's output that is looked at.
const KEPT: usize = 16 * 1024;
/// The most refusals that are passed on.
const REFUSALS: usize = 10;
const MEMORY: u64 = 256 << 20;
const CPU_MILLIS: u32 = 1000;
/// The oldest engine that can keep this computer off a private network. An older one takes
/// no notice of being asked, and the step would reach whatever this computer listens on.
const ISOLATES: (u32, u32) = (1, 48);
const TOO_OLD: &str = "The container engine on this computer is too old to give a step a \
    connection to the AI provider and nothing else, so update it and try again.";
const STOPPED: &str = "The connection to the AI provider stopped while the step ran.";

/// What a relay is made of and may reach.
pub struct RelayFor<'a> {
    /// An image that holds our program: the step image.
    pub image: ImageId,
    pub owner: Owner,
    /// The path of our program inside that image.
    pub program: &'a str,
    /// The names that are passed on, each on the secure port.
    pub hosts: &'a [&'a str],
}

/// A private network and its relay. Dropping it removes both.
#[derive(Debug)]
pub struct Relayed<'a> {
    engine: &'a ContainerEngine,
    network: String,
    relay: Option<ContainerId>,
}

/// One private network of this installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedNetwork {
    pub name: String,
    pub attempt: Option<AttemptId>,
    pub ticket: Option<TicketId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NetworkSummary {
    name: String,
    #[serde(default)]
    labels: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
struct NetworkAbout {
    #[serde(rename = "IPAM")]
    ipam: Ipam,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Ipam {
    #[serde(default)]
    config: Option<Vec<Addresses>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Addresses {
    #[serde(default)]
    subnet: Option<String>,
}

/// The lines of the relay's output a person is shown: what it refused and its count.
fn told(output: &str) -> Vec<String> {
    let lines = || output.lines().filter_map(|l| l.strip_prefix("relay: "));
    let mut told: Vec<String> = lines()
        .filter(|l| l.starts_with("refused"))
        .take(REFUSALS)
        .chain(lines().filter(|l| l.contains(" opened, ")))
        .map(|l| format!("Connection to the AI provider: {l}"))
        .collect();
    told.dedup();
    told
}

impl Relayed<'_> {
    /// The network the step is put on.
    pub fn network(&self) -> &str {
        &self.network
    }

    /// Where the step's program sends its connections.
    pub fn proxy(&self) -> String {
        format!("http://{NAME}:{PORT}")
    }

    /// Stops the relay, removes it and the network, and answers with what it counted. The
    /// container on the network has to be gone already.
    pub fn close(mut self) -> Result<Vec<String>, ContainerError> {
        let mut said = String::new();
        if let Some(id) = &self.relay {
            match self.engine.inspect(id) {
                Ok(relay) if relay.running => {}
                Ok(_) | Err(ContainerError::Missing(_)) => {
                    return Err(ContainerError::NoRelay(STOPPED.to_string()));
                }
                Err(other) => return Err(other),
            }
            self.engine.stop(id)?;
            said = self.engine.output_until(id, |_| false)?;
        }
        self.remove()?;
        Ok(told(&said))
    }

    fn remove(&mut self) -> Result<(), ContainerError> {
        if let Some(id) = &self.relay {
            self.engine.remove(id)?;
            self.relay = None;
        }
        self.engine.remove_network(&self.network)
    }
}

impl Drop for Relayed<'_> {
    fn drop(&mut self) {
        // What stays behind carries the labels the clean-up looks for. After `close` both
        // are gone, and removing them again is fine.
        let _ = self.remove();
    }
}

impl ContainerEngine {
    fn labels(&self, owner: &Owner) -> BTreeMap<String, String> {
        let mut labels = BTreeMap::from([
            (label("instance"), self.instance.clone()),
            (label("attempt"), owner.attempt.to_string()),
        ]);
        if let Some(ticket) = &owner.ticket {
            labels.insert(label("ticket"), ticket.to_string());
        }
        labels
    }

    /// Makes the private network and its relay, and returns once the relay takes connections.
    pub fn open_relay(&self, of: &RelayFor<'_>) -> Result<Relayed<'_>, ContainerError> {
        if self.newest_version()? < ISOLATES {
            return Err(ContainerError::NoRelay(TOO_OLD.to_string()));
        }
        let plain = |c: char| {
            if c.is_ascii_alphanumeric() || "_.-".contains(c) {
                c
            } else {
                '-'
            }
        };
        let instance: String = self.instance.chars().map(plain).collect();
        let network = format!("{PRODUCT}-{instance}-{}", of.owner.attempt);
        let body = serde_json::json!({
            "Name": network,
            "Driver": "bridge",
            "Internal": true,
            // The engine may be set to add these by itself, with a way to this computer.
            "EnableIPv6": false,
            "Labels": self.labels(&of.owner),
            // No address for this computer on the network either, where the engine can.
            "Options": { "com.docker.network.bridge.gateway_mode_ipv4": "isolated" },
        });
        let body = body.to_string().into_bytes();
        self.call(Method::Post, "/networks/create", Some(body), &[201])?;
        let mut made = Relayed {
            engine: self,
            network,
            relay: None,
        };
        let listen = format!("0.0.0.0:{PORT}");
        // The relay is on an open network too: it serves the private one only.
        let from = self.subnet(&made.network)?;
        let mut command = vec![of.program, "relay", "--listen", &listen, "--from", &from];
        for host in of.hosts {
            command.extend(["--allow", host]);
        }
        let spec = ContainerSpec {
            image: of.image.clone(),
            owner: of.owner.clone(),
            command: command.into_iter().map(String::from).collect(),
            env: Vec::new(),
            folder: "/".to_string(),
            memory_bytes: MEMORY,
            cpu_millis: CPU_MILLIS,
            network: Network::Open,
            behind: None,
            mounts: Vec::new(),
        };
        let request = spec.request(&self.data, &self.instance)?;
        let (_, answer) = self.call(Method::Post, "/containers/create", Some(request), &[201])?;
        let created: Created = decode(&answer, "a new container")?;
        let id = ContainerId::parse(&created.id)?;
        made.relay = Some(id.clone());
        let join = serde_json::json!({
            "Container": id.as_str(), "EndpointConfig": { "Aliases": [NAME] },
        });
        let path = format!("/networks/{}/connect", made.network);
        let join = join.to_string().into_bytes();
        self.call(Method::Post, &path, Some(join), &[200])?;
        self.start(&id)?;
        // A relay that stays silent breaks off the reading: the same failure as one that ends.
        let failed = |why: &str| {
            ContainerError::NoRelay(format!(
                "The connection to the AI provider could not be set up: {why}"
            ))
        };
        let said = self
            .output_until(&id, |said| said.contains(READY))
            .map_err(|e| failed(&e.to_string()))?;
        if said.contains(READY) {
            Ok(made)
        } else {
            Err(failed(said.lines().last().unwrap_or("it said nothing")))
        }
    }

    /// The newest version the engine speaks, asked each time: it may have been replaced.
    fn newest_version(&self) -> Result<(u32, u32), ContainerError> {
        let (status, body) = self.send(&self.calls, Method::Get, "/version".to_string(), None)?;
        if status != 200 {
            return Err(super::refusal(status, &body));
        }
        let found: Version = decode(&body, "its version")?;
        version(&found.api).ok_or_else(|| unreadable("its version"))
    }

    /// The addresses the engine gave a network.
    fn subnet(&self, network: &str) -> Result<String, ContainerError> {
        let path = format!("/networks/{}", encoded(network));
        let (_, body) = self.call(Method::Get, &path, None, &[200])?;
        let found: NetworkAbout = decode(&body, "a network")?;
        let subnets = found.ipam.config.into_iter().flatten();
        subnets
            .filter_map(|c| c.subnet)
            .find(|s| !s.contains(':'))
            .ok_or_else(|| unreadable("the addresses of a network"))
    }

    /// Asks a container to end, and ends it after a few seconds.
    fn stop(&self, id: &ContainerId) -> Result<(), ContainerError> {
        let path = format!("/containers/{}/stop?t=5", id.as_str());
        self.call(Method::Post, &path, None, &[204, 304, 404])
            .map(|_| ())
    }

    /// The last of a container's output, read until `enough` or the end of it.
    fn output_until(
        &self,
        id: &ContainerId,
        enough: impl Fn(&str) -> bool,
    ) -> Result<String, ContainerError> {
        let mut stream = self.logs(id, START)?;
        let mut kept = Vec::new();
        while let Some(piece) = stream.next_piece()? {
            kept.extend_from_slice(&piece.bytes);
            kept.drain(..kept.len().saturating_sub(KEPT));
            if enough(&String::from_utf8_lossy(&kept)) {
                break;
            }
        }
        Ok(String::from_utf8_lossy(&kept).into_owned())
    }

    /// The private networks of this installation.
    pub fn networks(&self) -> Result<Vec<ListedNetwork>, ContainerError> {
        let labels = [format!("{}={}", label("instance"), self.instance)];
        let filters = serde_json::json!({ "label": labels }).to_string();
        let path = format!("/networks?filters={}", encoded(&filters));
        let (_, body) = self.call(Method::Get, &path, None, &[200])?;
        let found: Vec<NetworkSummary> = decode(&body, "the list of networks")?;
        Ok(found
            .into_iter()
            .map(|one| {
                let labels = one.labels.unwrap_or_default();
                ListedNetwork {
                    name: one.name,
                    attempt: labels
                        .get(&label("attempt"))
                        .and_then(|a| AttemptId::parse(a).ok()),
                    ticket: labels
                        .get(&label("ticket"))
                        .and_then(|t| TicketId::parse(t).ok()),
                }
            })
            .collect())
    }

    /// Removes a network with no container on it. A missing one is fine.
    pub fn remove_network(&self, name: &str) -> Result<(), ContainerError> {
        let path = format!("/networks/{}", encoded(name));
        self.call(Method::Delete, &path, None, &[204, 404])
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_person_is_shown_of_the_relay_is_its_refusals_and_its_count() {
        let mut output = String::from("relay: listening on 0.0.0.0:3128\nrelay: opened a:443\n");
        for n in 0..20 {
            output.push_str(&format!("relay: refused b{n}:443: not allowed\n"));
        }
        output.push_str("relay: 1 opened, 20 refused, 0 not reached, 1 bytes out, 2 bytes back\n");
        let told = told(&output);
        assert_eq!(told.len(), REFUSALS + 1);
        assert_eq!(
            told[0],
            "Connection to the AI provider: refused b0:443: not allowed"
        );
        assert!(told[REFUSALS].contains("20 refused"), "{told:?}");
    }
}
