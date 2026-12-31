import type { ReactNode } from "react";
import { Entrance, Link, Select, Skeleton, When } from "../../../../vendor/petal/ui";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import type { Report } from "../../api/types/Report.ts";
import { dataOf, fetched, useQuery, useSteadyQuery } from "../../data/cache.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { AboutProduct } from "../../parts/AboutProduct.tsx";
import { day, duration } from "../../words/time.ts";
import { count } from "../../words/words.ts";
import { ProductSelect } from "../board/Filters.tsx";
import { type BarRow, Bars, DoneChart, OverChart, Panel, pointWords, TookChart } from "./charts.tsx";
import { byKind, change, lasted, stopWords } from "./figures.ts";
import "./reports.css";

const PERIODS = [
  [14, "The last two weeks"],
  [30, "The last month"],
  [90, "The last three months"],
] as const;

function Answer({ title, figure, says, href, tone }: { title: string; figure: ReactNode; says: string; href: string; tone?: "finished" | "needs" }) {
  return (
    <li>
      <Link go={go} href={href}>
        <span className="small">{title}</span>
        <strong className={`figures ${tone ?? ""} ${typeof figure === "number" ? "" : "worded"}`}>{figure}</strong>
        <span className="soft">{says}</span>
      </Link>
    </li>
  );
}

/** The four things a person wants to know, first and in big figures. */
function Answers({ report: r, days, key_ }: { report: Report; days: number; key_: string | null }) {
  const of = (path: string, more = ""): string => {
    const query = [key_ === null ? "" : `product=${key_}`, more].filter((part) => part !== "").join("&");
    return query === "" ? path : `${path}?${query}`;
  };
  const done = r.rest === 0 && (r.over.at(-1)?.finished ?? 0) > 0;
  const about = r.days_left === null ? null : r.days_left > 60 ? `${Math.round(r.days_left / 7)} weeks` : count(r.days_left, "day");
  return (
    <ul className="answers">
      <Answer
        title={`Finished in the last ${days} days`}
        figure={r.finished}
        tone="finished"
        says={change(r.finished, r.before, days)}
        href={of("/list", "status=done")}
      />
      <Answer
        title="Being built now"
        figure={r.building}
        says={r.building === 0 ? "Nothing is being worked on." : `${count(r.building, "ticket")} under way.`}
        href={of("/board")}
      />
      <Answer
        title="Waits for you"
        figure={r.waits}
        {...(r.waits > 0 ? { tone: "needs" as const } : {})}
        says={r.waits === 0 ? "Nothing needs you." : `${count(r.waits, "ticket")} ${r.waits === 1 ? "needs" : "need"} your word.`}
        href={r.waits === 0 ? of("/board") : of("/list", "status=needs_you")}
      />
      <Answer
        title="The rest is expected in"
        figure={done ? "All done" : about === null ? <span className="little">Too little to tell yet</span> : `about ${about}`}
        says={
          done
            ? "Nothing is left to build."
            : r.rest === 0
              ? "Nothing is waiting to be built."
              : about === null
                ? `${count(r.rest, "ticket")} left. A few more finished days will tell.`
                : `${count(r.rest, "ticket")} left, at the pace of the last two weeks.`
        }
        href={of("/timeline")}
      />
    </ul>
  );
}

function Over({ report: r }: { report: Report }) {
  const last = r.over.at(-1);
  if (last === undefined) return <Panel title="Work over time" says="There is no work to show yet." head={[]} rows={[]} />;
  const says = `${last.finished} of ${count(last.known, "known ticket")} ${last.finished === 1 ? "is" : "are"} finished. The rest is still open.`;
  return (
    <Panel title="Work over time" says={says} head={["When", "Known", "Finished"]} rows={r.over.map((p) => [pointWords(p.at, r.unit), p.known, p.finished])}>
      <OverChart says={says} over={r.over} unit={r.unit} />
    </Panel>
  );
}

function Done({ report: r, days, key_ }: { report: Report; days: number; key_: string | null }) {
  const tickets = r.days.flatMap((d) => d.tickets);
  const says = tickets.length === 0 ? `Nothing was finished in the last ${days} days.` : `Finished day by day: ${byKind(tickets)}.`;
  const open = (d: Report["days"][number]): string =>
    `/list?${key_ === null ? "" : `product=${key_}&`}only=${d.tickets.map((t) => t.key).join(",")}&finished=${d.day}`;
  return (
    <Panel
      title="What was finished"
      says={says}
      head={["Day", "Tickets"]}
      rows={r.days
        .filter((d) => d.tickets.length > 0)
        .map((d) => [day(d.day), <Link key={d.day} go={go} href={open(d)}>{`${d.tickets.length}: ${byKind(d.tickets)}`}</Link>])}>
      <DoneChart says={says} days={r.days} open={open} />
    </Panel>
  );
}

function HowLong({ report: r }: { report: Report }) {
  const { middle, slow, took } = r;
  if (middle === null || slow === null)
    return (
      <Panel
        title="How long a ticket takes"
        says="Too little to tell yet: no ticket that Claude or you began was finished in this period."
        head={[]}
        rows={[]}
      />
    );
  const says =
    took.length < 3
      ? `${count(took.length, "ticket")} finished so far, in ${lasted(middle)} from start to finish. Too few to say what is usual.`
      : `Half were finished within ${lasted(middle)} of being started, 9 of 10 within ${lasted(slow)}. Each dot is a ticket.`;
  return (
    <Panel
      title="How long a ticket takes"
      says={says}
      head={["Ticket", "From start to finish"]}
      rows={[...took].reverse().map((t) => [
        <Link key={t.key} go={go} href={`/ticket/${t.key}`}>
          {t.key} {t.title}
        </Link>,
        lasted(t.hours),
      ])}>
      <TookChart says={says} took={took} middle={middle} slow={slow} />
    </Panel>
  );
}

function HowItWent({ report: r }: { report: Report }) {
  const first =
    r.tried === 0
      ? "Claude finished no ticket in this period, so there is no first try to judge."
      : `${r.passed} of ${count(r.tried, "ticket")} that Claude built passed the first time.`;
  // One scale for both, so that five that failed are not longer than sixteen that passed.
  const most = Math.max(1, r.tried, ...r.stops.map((s) => s.tickets));
  return (
    <Panel title="What stops tickets" says={first} head={["What got in the way", "Tickets"]} rows={r.stops.map((s) => [stopWords(s), s.tickets])}>
      {r.tried > 0 && (
        <Bars
          most={most}
          rows={[{ name: "Passed the first time", lines: [{ of: "finished", value: r.passed, words: `${r.passed} of ${count(r.tried, "ticket")}` }] }]}
        />
      )}
      {r.stops.length === 0 ? (
        <p className="soft">Nothing stopped a ticket in this period.</p>
      ) : (
        <Bars
          most={most}
          rows={r.stops.map((s) => ({ name: stopWords(s), lines: [{ of: "stopped", value: s.tickets, words: count(s.tickets, "ticket") }] }))}
        />
      )}
    </Panel>
  );
}

function Where({ report: r, product }: { report: Report; product: ProductCard }) {
  const page = `/products/${product.key}`;
  const lines = (n: number): BarRow["lines"] => [{ of: "open", value: n, words: `${n} open` }];
  const areas = r.areas.map((a) => ({ name: a.id === null ? "No area" : a.name, lines: lines(a.open), href: `${page}/areas` }));
  const milestones = r.milestones.map((m) => ({ name: m.name, lines: lines(m.open), href: `${page}/milestones?open=${m.id}` }));
  const open = r.areas.reduce((sum, a) => sum + a.open, 0);
  return (
    <Panel
      title="Where the work is"
      says={open === 0 ? "No work is open." : `${count(open, "ticket")} ${open === 1 ? "is" : "are"} open, by area and by milestone.`}
      head={["Area or milestone", "Open"]}
      rows={[...r.areas.map((a) => [a.id === null ? "No area" : a.name, a.open]), ...r.milestones.map((m) => [m.name, m.open])]}>
      {areas.length > 0 && (
        <>
          <h3 className="small">Areas</h3>
          <Bars rows={areas} />
        </>
      )}
      {milestones.length > 0 && (
        <>
          <h3 className="small">Milestones</h3>
          <Bars rows={milestones} />
        </>
      )}
    </Panel>
  );
}

function Compare({ report: r, days }: { report: Report; days: number }) {
  const rows: BarRow[] = r.products.map((p) => ({
    name: p.name,
    lines: [
      { of: "finished", value: p.finished, words: `${p.finished} finished` },
      { of: "open", value: p.open, words: `${p.open} open` },
    ],
    href: `/reports?product=${p.key}&days=${days}`,
  }));
  return (
    <Panel
      title="The products side by side"
      says={`What each finished in the last ${days} days and has still open.`}
      head={["Product", "Finished", "Open", "Waits for you", "Usual time"]}
      rows={r.products.map((p) => [p.name, p.finished, p.open, p.waits, p.middle === null ? "Too little to tell" : lasted(p.middle)])}>
      <Bars rows={rows} />
    </Panel>
  );
}

function Use({ report: r, days, key_ }: { report: Report; days: number; key_: string | null }) {
  const used = r.products.filter((p) => p.seconds > 0).sort((a, b) => b.seconds - a.seconds);
  const all = used.reduce((sum, p) => sum + p.seconds, 0);
  const own = used.find((p) => p.key === key_);
  const says =
    all === 0
      ? `Claude did no work in the last ${days} days.`
      : key_ === null
        ? `Claude worked ${duration(all * 1000)} in the last ${days} days.`
        : `Claude worked ${duration((own?.seconds ?? 0) * 1000)} on this product, ${Math.round(((own?.seconds ?? 0) / all) * 100)} % of its time in the last ${days} days.`;
  return (
    <Panel title="Claude’s work by product" says={says} head={["Product", "Time Claude worked"]} rows={used.map((p) => [p.name, duration(p.seconds * 1000)])}>
      <Bars
        rows={used.map((p) => ({
          name: p.name,
          lines: [{ of: "claude", value: p.seconds, words: duration(p.seconds * 1000) }],
          href: `/products/${p.key}`,
          here: p.key === key_,
        }))}
      />
    </Panel>
  );
}

const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;

function Reported({ state, product, address }: { state: State; product: ProductCard | undefined; address: Address }) {
  const key = product?.key ?? null;
  const milestone = product === undefined ? 0 : Number(address.query.get("milestone"));
  const days = Number(address.query.get("days")) || 30;
  const loaded = useSteadyQuery<Report>(
    `/reports?days=${days}&zone=${encodeURIComponent(zone)}${key === null ? "" : `&product=${key}`}${milestone === 0 ? "" : `&milestone=${milestone}`}`,
  );
  const milestones = dataOf(useQuery<ProductDetail>(key === null ? null : `/products/${key}`))?.milestones ?? [];
  return (
    <>
      <div className="report-choices unnamed">
        <ProductSelect state={state} address={address} />
        <AboutProduct products={state.products} chosen={key} />
        {key !== null && (
          <Select
            label="Milestone"
            items={milestones.map((m) => ({ id: String(m.id), name: m.name }))}
            value={milestone === 0 ? "" : String(milestone)}
            empty="Any milestone"
            onChoose={(id) => go(withQuery(address, { milestone: id }))}
          />
        )}
        <Select
          label="Period"
          items={PERIODS.map(([n, words]) => ({ id: String(n), name: words }))}
          value={String(days)}
          onChoose={(d) => go(withQuery(address, { days: d }))}
        />
        <Link go={go} href={key === null ? "/list" : `/list?product=${key}`} className="button main">
          See the tickets
        </Link>
      </div>
      {loaded.kind === "loading" ? (
        <div className="panels">
          <Skeleton rows={5} height={48} />
          <Skeleton rows={5} height={48} />
        </div>
      ) : (
        <When {...fetched(loaded)} rows={6}>
          {(report) => (
            <Entrance view="reports">
              <Answers report={report} days={days} key_={key} />
              <div className="panels">
                <Over report={report} />
                <Done report={report} days={days} key_={key} />
                <HowLong report={report} />
                <HowItWent report={report} />
                {product === undefined ? <Compare report={report} days={days} /> : <Where report={report} product={product} />}
                <Use report={report} days={days} key_={key} />
              </div>
            </Entrance>
          )}
        </When>
      )}
    </>
  );
}

export function ReportsPage({ state, address }: { state: State; address: Address }) {
  const built = state.products.filter((p) => p.open + p.done > 0);
  const product = built.find((p) => p.key === address.query.get("product"));
  return (
    <main className="page reports">
      <h1 className="unseen">{product === undefined ? "Reports on all products" : `Reports on ${product.name}`}</h1>
      {built.length === 0 ? (
        <p className="gone">Reports appear once a product has tickets.</p>
      ) : (
        <Reported key={product?.key ?? ""} state={{ ...state, products: built }} product={product} address={address} />
      )}
    </main>
  );
}
