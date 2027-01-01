import { Button, Confirm, Field, Link, Radios } from "petal";
import { useState } from "react";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { Package } from "../../api/types/Package.ts";
import type { Product } from "../../api/types/Product.ts";
import type { Question } from "../../api/types/Question.ts";
import type { Schedule } from "../../api/types/Schedule.ts";
import { attempt, put, send, sends } from "../../data/cache.ts";
import { go } from "../../data/url.ts";
import { Libraries, stillUsed } from "../../parts/Libraries.tsx";
import { QuestionView } from "../../parts/QuestionView.tsx";
import { Section } from "../../parts/Section.tsx";
import { Sites } from "../../parts/Sites.tsx";
import { ago, until, useMinute } from "../../words/time.ts";
import { changedThere, whoUses } from "../../words/words.ts";
import { Keys } from "./Keys.tsx";
import { Name } from "./Name.tsx";
import "./parts.css";

const INTERNET = { no: "It cannot reach the internet", yes: "It may use the internet" } as const;
const PUBLISH = { ask: "Ask me before publishing it", auto: "Publish it by itself" } as const;
const KEEP = { on: "Keep a private copy on GitHub", off: "Only on this computer" } as const;
/** For a library the person said yes to publishing: its repository is public, or becomes so. */
const KEEP_OPEN = { ...KEEP, on: "Keep a copy on GitHub" } as const;

/** Why a check files no more tickets. */
const STOPPED: Record<string, string> = {
  unchanged: "It stopped filing tickets: finished ones left the same items waiting.",
  dropped: "It stopped filing tickets, because its ticket was dropped.",
};

/** What a check that files tickets found at its last look, and what came of it. */
function Found({ schedule: s }: { schedule: Schedule }) {
  const items = s.found === 1 ? "item" : "items";
  return (
    <>
      <p className="small figures">
        {s.found !== null && (s.found === 0 ? "Found nothing waiting. " : `Found ${s.found} ${items} waiting. `)}
        {s.dropped > 0 && `Left out for their characters or length: ${s.dropped}. `}
        {s.ticket !== null && (
          <>
            Its last ticket:{" "}
            <Link go={go} href={`/ticket/${s.ticket}`}>
              {s.ticket}
            </Link>
          </>
        )}
      </p>
      {s.note !== null && <p className="soft small">{s.note}</p>}
      {s.stopped !== null && <p className="stuck small">{STOPPED[s.stopped]}</p>}
    </>
  );
}

function ScheduleRow({ schedule: s }: { schedule: Schedule }) {
  const now = useMinute();
  const [open, setOpen] = useState(false);
  return (
    <li className="schedule">
      <div>
        <p>{s.name}</p>
        <p className="soft small figures">
          {s.enabled ? (s.next_run_at === null ? "On" : `Next at ${until(s.next_run_at)}`) : "Off"}
          {s.last_run_at !== null && `. Last ${s.checks ? "looked" : "ran"} ${ago(s.last_run_at, now)}`}
          {s.last_ok === false && <span className="stuck">, and it did not work</span>}
        </p>
        {s.checks && <Found schedule={s} />}
        {open && <pre className="log">{s.last_output}</pre>}
      </div>
      <span className="across">
        {s.last_output !== null && s.last_output !== "" && (
          <Button kind="bare" onPress={() => setOpen(!open)}>
            {open ? "Hide what it said" : "What it said"}
          </Button>
        )}
        {s.stopped !== null && s.enabled && (
          <Button label={`Start ${s.name} again`} onPress={() => send("PATCH", `/schedules/${s.id}`, { enabled: true }, ["state"])}>
            Start again
          </Button>
        )}
        <Button label={`Turn ${s.name} ${s.enabled ? "off" : "on"}`} onPress={() => send("PATCH", `/schedules/${s.id}`, { enabled: !s.enabled }, ["state"])}>
          {s.enabled ? "Turn off" : "Turn on"}
        </Button>
      </span>
    </li>
  );
}

/** The outside sites it may reach. A refusal keeps what was typed. */
function OutsideSites({ product: p }: { product: Product }) {
  const [host, setHost] = useState("");
  const [purpose, setPurpose] = useState("");
  const path = `/products/${p.key}/sources`;
  const add = async (): Promise<void> => {
    await send("POST", path, { host, purpose }, ["state"]);
    setHost("");
    setPurpose("");
  };
  return (
    <>
      <h3>Outside sites</h3>
      <p>The sites it needs, and what for. Building it may reach each one, and names below it, such as www in front of the name.</p>
      {p.sources.length > 0 && !p.internet && (
        <p className="stuck">The internet is off, so the finished product cannot reach these sites. Building it still can.</p>
      )}
      {p.sources.length === 0 ? (
        <p className="soft">None yet.</p>
      ) : (
        <Sites
          sites={p.sources}
          action={(site) => (
            <Button label={`Remove ${site.host}`} onPress={() => send("DELETE", `${path}/${encodeURIComponent(site.host)}`, undefined, ["state"])}>
              Remove
            </Button>
          )}
        />
      )}
      <form className="add-site" onSubmit={sends(add)}>
        <label>
          <span className="small soft">Name of the site</span>
          <input /* petal: Field has no placeholder */
            className="field"
            placeholder="example.com"
            autoCapitalize="none"
            spellCheck={false}
            value={host}
            onChange={(event) => setHost(event.target.value)}
          />
        </label>
        <Field label="What it is for" value={purpose} onChange={setPurpose} />
        <Button submit>Add site</Button>
      </form>
    </>
  );
}

/** Its copy on GitHub: where it is, how fresh it is and what stopped it. */
function OnGitHub({
  product: p,
  pack,
  connected,
  asked,
  onChoose,
}: {
  product: Product;
  /** Its package, when it is a library given out as one. */
  pack: Package | null;
  connected: boolean;
  asked: Question | undefined;
  onChoose: (keep: boolean) => void;
}) {
  const now = useMinute();
  // A release is out there: the repository was made public, and stopping the publishing does not hide it again.
  const open = pack !== null && pack.open;
  return (
    <Section name="On GitHub" unnamed>
      <p className="soft">A repository is a place on GitHub that holds one product’s files and their history.</p>
      {p.github_url !== null && (
        <p className="address">
          Its repository:{" "}
          <a href={p.github_url} target="_blank" rel="noreferrer">
            {p.github_url.replace(/^https:\/\//, "")}
          </a>
        </p>
      )}
      {open && <p>It is public: anyone can read and copy it. To hide it, make the repository private on GitHub.</p>}
      {p.github_sent_at !== null ? (
        <p className="figures">Last updated {ago(p.github_sent_at, now)}.</p>
      ) : (
        p.github && <p>It has not been updated on GitHub yet.</p>
      )}
      {p.github && p.github_note !== null && <p className="stuck">{p.github_note}</p>}
      {asked !== undefined && <QuestionView question={asked} source={false} />}
      {/* The way back to the question after "Not now". */}
      {asked === undefined && p.github && connected && changedThere(p.github_note) && (
        <div>
          <Button onPress={() => onChoose(true)}>Ask me about the changes again</Button>
        </div>
      )}
      <Radios
        label="Keep a copy on GitHub?"
        words={open || (pack?.publish && !pack.only) ? KEEP_OPEN : KEEP}
        value={p.github ? "on" : "off"}
        onChoose={(v) => onChoose(v === "on")}
      />
      {p.github && !connected && (
        <p className="stuck">
          GitHub is not connected, so nothing is sent there.{" "}
          <Link go={go} href="/settings/github">
            Connect GitHub
          </Link>
        </p>
      )}
      {p.github_url !== null && (
        <p className="soft small">
          {p.github
            ? "Choosing “Only on this computer” stops the updates and deletes nothing on GitHub."
            : "What is on GitHub stays there; nothing was deleted."}
        </p>
      )}
    </Section>
  );
}

/** The letters in front of its ticket numbers; changing them puts a field in their place. */
function Letters({ product: p }: { product: Product }) {
  const [letters, setLetters] = useState<string | null>(null);
  const save = async (): Promise<void> => {
    const to = letters?.trim().toUpperCase() ?? "";
    if (to === "" || to === p.key) return setLetters(null);
    await send("PATCH", `/products/${p.key}`, { key: to }, ["state", "tickets"]);
    setLetters(null);
  };
  if (letters !== null)
    return (
      <form className="stack" onSubmit={sends(save)}>
        <div className="across add-named">
          <input /* petal: Field cannot stop at three letters, or take the focus as it appears */
            className="field"
            autoFocus
            maxLength={3}
            aria-label="Letters before ticket numbers"
            value={letters}
            onChange={(event) => setLetters(event.target.value)}
          />
          <Button submit>Save letters</Button>
        </div>
        <p className="soft small">2 or 3 letters. The old ones keep working.</p>
      </form>
    );
  return (
    <div className="across">
      <p>
        Tickets are numbered {p.key}-1, {p.key}-2 and so on.
      </p>
      <Button onPress={() => setLetters(p.key)}>Change letters</Button>
    </div>
  );
}

/** Everything that decides how one product runs. Removing it is last, on its own. */
export function HowItRuns({ detail, connected, questions }: { detail: ProductDetail; connected: boolean; questions: State["questions"] }) {
  const { product: p } = detail;
  const own = questions.filter((q) => q.product_id === p.id);
  const asked = own.find((q) => q.kind === "publish" || q.kind === "publish_new");
  const path = `/products/${p.key}`;
  const save = (
    change: Partial<Pick<Product, "internet" | "publish_auto" | "github">> & { publish_package?: boolean; package_only?: boolean; package_fine?: string[] },
  ) => attempt(send<Product>("PATCH", path, change, ["state"]));
  return (
    <>
      <Section name="Name">
        <Name detail={detail} />
        <Letters product={p} />
      </Section>
      <Section name="Internet" unnamed>
        <Radios label="May it use the internet?" words={INTERNET} value={p.internet ? "yes" : "no"} onChoose={(v) => void save({ internet: v === "yes" })} />
        <OutsideSites product={p} />
      </Section>
      {detail.keys.length > 0 && (
        <Section name="Keys">
          <Keys product={p} keys={detail.keys} />
        </Section>
      )}
      <Section name="When a change is finished" unnamed>
        <Radios
          label="When a change is finished"
          words={PUBLISH}
          value={p.publish_auto ? "auto" : "ask"}
          onChoose={(v) => void save({ publish_auto: v === "auto" })}
        />
        <div className="across">
          <p>
            {p.public_url === null ? (
              "It is only on this computer."
            ) : (
              <>
                Published at{" "}
                <a href={p.public_url} target="_blank" rel="noreferrer">
                  {p.public_url}
                </a>
                {p.kind === "artifact" && ". Only you can open it until you share it in Claude."}
              </>
            )}
          </p>
          <span className="across">
            <Button
              kind={p.public_url === null && asked === undefined ? "main" : "second"}
              onPress={() => send("POST", `${path}/publish`, undefined, ["state"])}>
              {p.public_url === null ? "Publish it" : "Publish it again"}
            </Button>
            {p.kind === "artifact" && p.public_url !== null && (
              <Button onPress={() => send("POST", `${path}/publish`, { new_page: true }, ["state"])}>Publish as a new page</Button>
            )}
          </span>
        </div>
        {asked !== undefined && <QuestionView question={asked} source={false} />}
      </Section>
      <OnGitHub
        product={p}
        pack={detail.libraries.package}
        connected={connected}
        asked={own.find((q) => q.kind === "github")}
        onChoose={(github) => void save({ github })}
      />
      <Section name="Libraries">
        <Libraries
          name={p.name}
          libraries={detail.libraries}
          ready={connected && p.github}
          onPublish={(publish_package, package_only) => save({ publish_package, package_only })}
          onFine={(package_fine) => save({ package_fine })}
        />
      </Section>
      <Section name="Things it does by the clock">
        {detail.schedules.length === 0 ? (
          <p className="soft">None yet. Ask for a change to add one.</p>
        ) : (
          <ul className="ruled">
            {detail.schedules.map((s) => (
              <ScheduleRow key={s.id} schedule={s} />
            ))}
          </ul>
        )}
      </Section>
      <Section name="Remove it">
        {detail.libraries.used_by.length > 0 && <p className="stuck">{stillUsed(detail.libraries.used_by.map((u) => u.name))}</p>}
        <div className="across">
          <div>
            <p>
              The product stops and leaves mandalia. Its folder stays on this computer.
              {p.github_url !== null && " Its copy on GitHub stays too."}
            </p>
            {detail.used_by.length > 0 && <p className="stuck">{whoUses(detail.used_by, p.name)} and will not reach it any more.</p>}
          </div>
          <Confirm
            name="Remove this product"
            onYes={async () => {
              await send("DELETE", path, undefined, ["state", "tickets"]);
              // /state is still being fetched: with the old list, /products would lead back to this product.
              put<State>("/state", (s) => ({ ...s, products: s.products.filter((other) => other.id !== p.id) }));
              go("/products", "replace");
            }}
          />
        </div>
      </Section>
    </>
  );
}
