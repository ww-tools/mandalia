//! Against a stand-in for docker that keeps what Tailscale would say in files.
#[cfg(test)]
use super::*;
use store::Store;

const LINK: &str = "https://login.tailscale.com/a/5ec12e7";
const RUNNING: &str = r#"{"BackendState":"Running","AuthURL":"","Self":{"DNSName":"mandalia.tail1234.ts.net.","UserID":7,"Online":true,"KeyExpiry":"2999-01-01T00:00:00Z"},"User":{"7":{"LoginName":"wren@example.com"}},"CertDomains":["mandalia.tail1234.ts.net"]}"#;
const NEEDS_LOGIN: &str = r#"{"BackendState":"NeedsLogin","AuthURL":""}"#;

/// `$0` is this script, so what it keeps lies beside it. `up` gives the link and then what
/// `signs-in` holds; a file `broken` makes the status fail and print the link.
const DOCKER: &str = r#"d=${0%/*}
echo "$*" >> "$d/calls"
case "$1 $2" in
'image inspect') exit 0 ;;
'run -d') touch "$d/container" ;;
'rm -f') rm -f "$d/container" ;;
'volume create') touch "$d/volume" ;;
'volume rm') rm -f "$d/volume" ;;
'container inspect')
  [ -f "$d/container" ] || exit 1
  case "$*" in
  *NetworkSettings*) echo '{"t-core":{"IPAddress":"172.20.0.9"}}' ;;
  *) echo "true tailscale/tailscale:v1.92.5" ;;
  esac ;;
'exec t-tailscale')
  shift 6
  case "$*" in
  'status --json')
    if [ -f "$d/broken" ]; then echo "open the volume at SECRET-KEY, or visit LINK" >&2; exit 1; fi
    cat "$d/status" ;;
  up*) echo "To authenticate, visit: LINK" >&2; cp "$d/signs-in" "$d/status"; exit 1 ;;
  'serve status --json')
    printf '{"TCP":{'
    s=; for p in $(cat "$d/ports" 2>/dev/null); do printf '%s"%s":{"HTTPS":true}' "$s" "$p"; s=,; done
    printf '},"Web":{}}' ;;
  'serve --bg '*)
    if [ -f "$d/no-https" ]; then echo "Serve is not enabled. To enable, visit: https://login.tailscale.com/f/serve?node=n1"; exit 124; fi
    p=${3#--https=}; echo "$p" >> "$d/ports" ;;
  'serve --https='*) p=${2#--https=}; grep -vx "$p" "$d/ports" > "$d/left"; mv "$d/left" "$d/ports" ;;
  esac ;;
esac
"#;

struct World {
    e: Arc<Engine>,
    dir: std::path::PathBuf,
}

async fn world(name: &str) -> World {
    let server = std::env::var("TEST_DATABASE_URL").expect("run these with sh tools/database-tests.sh");
    let mut c = <sqlx::PgConnection as sqlx::Connection>::connect(&server).await.unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}"))).execute(&mut c).await.unwrap();
    let (address, options) = server.split_once('?').unwrap_or((&server, ""));
    let store = Store::open(&format!("{}/{name}?{options}", address.rsplit_once('/').unwrap().0)).await.unwrap();
    let dir = std::env::temp_dir().join(format!("mandalia-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("docker.sh"), DOCKER.replace("LINK", LINK)).unwrap();
    let config = crate::Config { name: "t".into(), data: dir.clone(), products: dir.clone(), step_image: "step:1".into(), template: dir.clone(), scripted: false, port: 7700, claude_of: "t".into() };
    let mut e = Engine::new(store, config);
    Arc::get_mut(&mut e).unwrap().docker.program = vec!["sh".into(), dir.join("docker.sh").display().to_string()];
    World { e, dir }
}

impl World {
    fn set(&self, file: &str, text: &str) {
        std::fs::write(self.dir.join(file), text).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("calls")).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    fn ports(&self) -> BTreeSet<u16> {
        std::fs::read_to_string(self.dir.join("ports")).unwrap_or_default().lines().map(|l| l.parse().unwrap()).collect()
    }

    fn said(&self, what: &str) -> usize {
        self.calls().iter().filter(|c| c.contains(what)).count()
    }

    async fn until(&self, state: State) -> Shown {
        for _ in 0..200 {
            let shown = self.e.phone_shown();
            if shown.state == state {
                return shown;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never {state:?}, but {:?}: {:?}", self.e.phone_shown(), self.calls());
    }

    /// Switched on and signed in by the person.
    async fn connected(&self) {
        self.set("status", NEEDS_LOGIN);
        self.set("signs-in", RUNNING);
        self.e.connect_phone().await.unwrap();
        self.until(State::Connected).await;
    }
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn switching_it_on_starts_one_labelled_container_without_published_ports_or_the_docker_socket_disconnecting_removes_the_container_and_its_volume_and_the_phone_address() {
    let w = world("tailscale_on_off").await;
    w.e.look_at_phone(false).await;
    assert!(w.calls().is_empty(), "nothing before the person switches it on");
    w.connected().await;
    w.e.look_at_phone(false).await;
    w.e.connect_phone().await.unwrap();
    w.e.look_at_phone(true).await;
    let runs: Vec<String> = w.calls().into_iter().filter(|c| c.starts_with("run ")).collect();
    assert_eq!(runs.len(), 1, "{runs:?}");
    let words: Vec<&str> = runs[0].split(' ').collect();
    for pair in [["--label", "mandalia.name=t"], ["--restart", "unless-stopped"], ["--network", "t-core"], ["--mount", "type=volume,src=t-tailscale,dst=/var/lib/tailscale"], ["--log-driver", "none"]]
    {
        assert!(words.windows(2).any(|w| w == pair), "{pair:?} in {runs:?}");
    }
    assert!(runs[0].contains(IMAGE) && runs[0].contains("--tun=userspace-networking"), "{runs:?}");
    assert!(!words.iter().any(|w| ["-p", "-P", "--publish", "--privileged", "--cap-add", "--device"].contains(w) || w.contains("docker.sock")), "{runs:?}");
    assert_eq!(w.said("--hostname=mandalia"), 1);
    let phone = w.e.phone().unwrap();
    assert_eq!((phone.host.as_str(), phone.login.as_str(), phone.from.to_string().as_str()), ("mandalia.tail1234.ts.net", "wren@example.com", "172.20.0.9"));
    assert_eq!(w.e.phone_shown().address.as_deref(), Some("https://mandalia.tail1234.ts.net"));
    // A new start of mandalia believes the same container again, before anything is served.
    w.e.set_phone(None);
    w.e.resume_phone().await;
    assert_eq!(w.e.phone().unwrap().from.to_string(), "172.20.0.9");

    w.e.disconnect_phone().await.unwrap();
    assert!(!w.dir.join("container").exists() && !w.dir.join("volume").exists());
    assert_eq!((w.calls().iter().filter(|c| *c == "rm -f t-tailscale").count(), w.said("volume rm -f t-tailscale")), (2, 1), "one rm before the run, one now");
    assert!(w.e.phone().is_none() && w.e.store.kept(KEPT).await.unwrap().is_none());
    assert_eq!(w.e.phone_shown(), Shown::default());
    w.e.look_at_phone(false).await;
    assert!(!w.dir.join("container").exists(), "it stays off");
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn adding_or_removing_a_product_changes_what_is_served_without_a_new_sign_in_and_funnel_is_never_switched_on() {
    let w = world("tailscale_serve").await;
    let port = |id: i64| u16::try_from(FIRST_PORT + id).unwrap();
    let books = w.e.store.adopt_product("BKS", "books", "Books", "c0", true).await.unwrap();
    w.connected().await;
    assert_eq!(w.ports(), BTreeSet::from([443, port(books.id)]));
    let signed_in = w.said(" up ");
    let games = w.e.store.adopt_product("GMS", "games", "Games", "c0", true).await.unwrap();
    w.e.look_at_phone(false).await;
    assert_eq!(w.ports(), BTreeSet::from([443, port(books.id), port(games.id)]));
    w.e.store.remove_product(books.id).await.unwrap();
    w.e.look_at_phone(false).await;
    assert_eq!(w.ports(), BTreeSet::from([443, port(games.id)]));
    assert!(w.said("http://t-engine:7700") == 3 && w.said(&format!("serve --https={} off", port(books.id))) == 1, "{:?}", w.calls());
    // Nothing changed, so nothing is set.
    let before = w.said("serve --");
    w.e.look_at_phone(false).await;
    assert_eq!((w.said("serve --") - before, w.said(" up "), w.said("funnel")), (0, signed_in, 0), "only the status is asked");

    // An account without secure addresses is given Tailscale's page for that, and it is asked once.
    w.set("status", &RUNNING.replace(r#"["mandalia.tail1234.ts.net"]"#, "null"));
    w.set("no-https", "");
    let asked = w.said("serve --bg");
    w.e.look_at_phone(false).await;
    w.e.look_at_phone(false).await;
    let shown = w.e.phone_shown();
    assert_eq!((shown.state, shown.link.as_deref()), (State::Https, Some("https://login.tailscale.com/f/serve?node=n1")));
    assert_eq!(w.said("serve --bg") - asked, 1);
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn a_signed_out_or_expired_connection_is_shown_with_what_to_do_and_neither_the_sign_in_link_nor_anything_from_the_volume_is_written_to_a_log() {
    let w = world("tailscale_out").await;
    w.connected().await;
    assert!(w.calls().iter().any(|c| c.starts_with("run ") && c.contains("--log-driver none")), "what the program prints is kept nowhere");
    let expired = RUNNING.replace("2999", "2001");
    for status in [NEEDS_LOGIN, expired.as_str()] {
        w.set("status", status);
        w.e.look_at_phone(false).await;
        assert_eq!(w.e.phone_shown(), Shown { state: State::SignedOut, link: None, address: None });
        // Asked for by the person, Tailscale's page for a new sign-in is shown.
        w.set("signs-in", &format!(r#"{{"BackendState":"NeedsLogin","AuthURL":"{LINK}"}}"#));
        w.e.look_at_phone(true).await;
        let shown = w.e.phone_shown();
        assert_eq!((shown.state, shown.link.as_deref()), (State::SignedOut, Some(LINK)));
    }
    assert_eq!(w.said("--force-reauth"), 1, "only for the expired one");
    w.set("status", &RUNNING.replace(r#""Online":true"#, r#""Online":false"#));
    w.e.look_at_phone(false).await;
    assert_eq!(w.e.phone_shown().state, State::Unreachable);
    w.set("broken", "");
    w.set("ports", "");
    w.e.look_at_phone(false).await;
    assert_eq!(w.e.phone_shown().state, State::Unreachable);
    // The link is shown and nowhere else: not in what mandalia records or keeps.
    let kept = w.e.store.kept(KEPT).await.unwrap().unwrap().to_string();
    let recorded = format!("{kept} {:?} {:?}", w.e.store.problems().await.unwrap(), w.e.store.events_after(0).await.unwrap());
    assert!(!recorded.contains("5ec12e7") && !recorded.contains("SECRET-KEY"), "{recorded}");
    // And nothing copies or reads the volume.
    assert!(!w.calls().iter().any(|c| c.starts_with("cp ") || c.starts_with("logs ") || c.contains(" cat ")), "{:?}", w.calls());
    assert_eq!(w.said("src=t-tailscale"), 1, "only its own container has the volume");
}
