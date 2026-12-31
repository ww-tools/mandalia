import { type KeyboardEvent, useRef, useState } from "react";
import { Button, Radios, Select } from "../../../../vendor/petal/ui";
import { useMatches } from "../../../../vendor/petal/ui/scroller.ts";
import type { State } from "../../api/shapes.ts";
import type { Hours } from "../../api/types/Hours.ts";
import type { WorkHours } from "../../api/types/WorkHours.ts";
import { send } from "../../data/cache.ts";
import { saveSettings } from "../../data/settings.ts";
import { HoursWait } from "../../parts/HoursWait.tsx";
import { Section } from "../../parts/Section.tsx";
import { Switch } from "../../parts/Switch.tsx";
import { DAYS, HOURS, hourName, sentence } from "../../words/hours.ts";
import { day } from "../../words/time.ts";
import "./hours.css";

const WEEK = DAYS.map((_, day) => day);
const NIGHT = HOURS.filter((h) => h >= 22 || h < 8);
const chosenBy = (of: (day: number) => number[]) => WEEK.map(of) as Hours["days"];

const QUICK = {
  Nights: chosenBy(() => NIGHT),
  Weekdays: chosenBy((day) => (day < 5 ? HOURS : [])),
  Weekend: chosenBy((day) => (day < 5 ? [] : HOURS)),
  Clear: chosenBy(() => []),
};

const KEYS: Record<string, [number, number]> = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] };

/** A tick box for every hour of the week: days down and hours across, turned on its side on a narrow window. */
function Grid({ name, days, onChange }: { name: string; days: Hours["days"]; onChange: (days: Hours["days"]) => void }) {
  const narrow = useMatches("(max-width: 700px)");
  const rows = narrow ? HOURS : WEEK;
  const columns = narrow ? WEEK : HOURS;
  // One stop for the Tab key; the arrows move from there.
  const [at, setAt] = useState<[number, number]>([0, 0]);
  const boxes = useRef(new Map<string, HTMLInputElement>());

  const move = (event: KeyboardEvent, row: number, column: number): void => {
    const by = KEYS[event.key];
    if (!by) return;
    event.preventDefault();
    const next = `${Math.min(Math.max(row + by[0], 0), rows.length - 1)} ${Math.min(Math.max(column + by[1], 0), columns.length - 1)}`;
    boxes.current.get(next)?.focus();
  };
  const toggle = (day: number, hour: number): void => {
    const had = days[day] ?? [];
    const now = had.includes(hour) ? had.filter((h) => h !== hour) : [...had, hour].sort((a, b) => a - b);
    onChange(days.map((hours, d) => (d === day ? now : hours)) as Hours["days"]);
  };

  return (
    <table className="hours-grid small" aria-label={`Hours for ${name}`}>
      <thead>
        <tr>
          <td />
          {columns.map((column) =>
            narrow ? (
              <th key={column} scope="col">
                <abbr title={DAYS[column]}>{DAYS[column]?.slice(0, 2)}</abbr>
              </th>
            ) : column % 3 === 0 ? (
              <th key={column} scope="colgroup" colSpan={3} className="hour-head figures">
                {hourName(column)}
              </th>
            ) : null,
          )}
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row}>
            <th scope="row" className="figures">
              {narrow ? hourName(row) : DAYS[row]?.slice(0, 3)}
            </th>
            {columns.map((column) => {
              const [day, hour] = narrow ? [column, row] : [row, column];
              const words = `${DAYS[day]} ${hourName(hour)}`;
              return (
                <td key={column}>
                  <label className="hour" title={words}>
                    <input
                      type="checkbox"
                      ref={(box) => {
                        if (box) boxes.current.set(`${row} ${column}`, box);
                      }}
                      aria-label={`${name}, ${words}`}
                      tabIndex={at[0] === row && at[1] === column ? 0 : -1}
                      checked={days[day]?.includes(hour) ?? false}
                      onChange={() => toggle(day, hour)}
                      onFocus={() => setAt([row, column])}
                      onKeyDown={(event) => move(event, row, column)}
                    />
                  </label>
                </td>
              );
            })}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Row({ name, hours, onChange }: { name: string; hours: Hours; onChange: (hours: Hours) => void }) {
  return (
    <Section name={name}>
      <Radios
        label={`When mandalia works on ${name.toLowerCase()}`}
        words={{ any: "Any time", chosen: "Chosen hours", never: "Never" }}
        value={hours.when}
        onChoose={(when) => onChange({ ...hours, when })}
      />
      <p>{sentence(name, hours)}</p>
      {hours.when === "chosen" && (
        <>
          <div className="across">
            {Object.entries(QUICK).map(([words, days]) => (
              <Button key={words} onPress={() => onChange({ ...hours, days })}>
                {words}
              </Button>
            ))}
          </div>
          <Grid name={name} days={hours.days} onChange={(days) => onChange({ ...hours, days })} />
        </>
      )}
    </Section>
  );
}

/** Which products mandalia may hunt by itself, each with the day of its last hunt. */
function Hunted({ products }: { products: State["products"] }) {
  return (
    <Section name="Products to hunt">
      <p className="soft small">
        In the hours for performance hunts, mandalia starts them itself, one at a time. It passes over a product with no finished version, with nothing new
        since its last hunt, or hunted less than 7 days ago.
      </p>
      <ul className="hunted">
        {products.map((p) => (
          <li key={p.id}>
            <span>
              <span>{p.name}</span>
              <span className="soft small">{p.hunting ? "Being hunted now" : p.hunted_at === null ? "Never hunted" : `Last hunt ${day(p.hunted_at)}`}</span>
            </span>
            <Switch
              label={`Performance hunts of ${p.name}`}
              on={p.hunts_itself}
              onChange={(on) => void send("PATCH", `/products/${p.key}`, { hunts_itself: on }, ["state"])}
            />
          </li>
        ))}
      </ul>
    </Section>
  );
}

/** The browser's zones, with the one kept when it is not among them. */
function zones(kept: string): { id: string; name: string }[] {
  const all = new Set(["UTC", kept, ...Intl.supportedValuesOf("timeZone")]);
  return [...all].sort().map((id) => ({ id, name: id.replaceAll("_", " ") }));
}

export function HoursSettings({ state }: { state: State }) {
  const kept = state.settings.hours;
  const zone = kept.zone || Intl.DateTimeFormat().resolvedOptions().timeZone;
  // The first change takes the browser's time zone with it.
  const save = (change: Partial<WorkHours>): unknown => saveSettings({ hours: { ...kept, zone, ...change } });
  return (
    <div className="work-hours">
      <p className="soft">
        When mandalia works by itself. A step that is running is always finished. Planning, and putting out what is finished, go on at any hour.
      </p>
      <HoursWait state={state} />
      <Row name="Tickets" hours={kept.tickets} onChange={(tickets) => save({ tickets })} />
      <Row name="Performance hunts" hours={kept.hunts} onChange={(hunts) => save({ hunts })} />
      <p className="soft small">
        A performance hunt you start yourself begins at once. “Never” leaves the tickets of a finished hunt to the hours for tickets.
      </p>
      {state.products.length > 0 && <Hunted products={state.products} />}
      <Section name="Time zone">
        <div className="narrow">
          <Select label="The hours are by the clock in" items={zones(zone)} value={zone} onChoose={(id) => save({ zone: id })} />
        </div>
      </Section>
    </div>
  );
}
