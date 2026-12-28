import type { ProductDetail, State } from "../../api/shapes.ts";
import type { Day } from "../../api/types/Day.ts";
import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import { dataOf, useQuery, useSteadyQuery } from "../../data/cache.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { AboutProduct } from "../../ui/AboutProduct.tsx";
import { Link } from "../../ui/Link.tsx";
import { NamedSelect } from "../../ui/Select.tsx";
import { SelectBox } from "../../ui/SelectBox.tsx";
import { Skeleton, When } from "../../ui/Waiting.tsx";
import { day } from "../../words/time.ts";
import { count } from "../../words/words.ts";
import { ProductSelect } from "../board/Filters.tsx";
import { BarChart, LineChart } from "./charts.tsx";
import { daysLeft, weeksOf } from "./figures.ts";
import "./reports.css";

const PERIODS = [
  [14, "The last two weeks"],
  [30, "The last month"],
  [90, "The last three months"],
] as const;

function Summary({ product, days }: { product: ProductCard; days: readonly Day[] }) {
  const more = daysLeft(days);
  const total = product.done + product.open;
  return (
    <p className="report-summary">
      {product.open === 0 ? `All ${count(total, "ticket")} are finished.` : `${product.done} of ${count(total, "ticket")} are finished.`}
      {more !== null && ` At the pace of the last two weeks, the rest takes about ${count(more, "more day")}.`}
    </p>
  );
}

function Progress({ milestones, address }: { milestones: readonly MilestoneRow[]; address: Address }) {
  if (milestones.length === 0) return null;
  return (
    <section>
      <div className="head">
        <h2>Milestones</h2>
      </div>
      <ul className="ruled">
        {milestones.map((m) => {
          const all = m.done + m.open;
          return (
            <li key={m.id} className="progress-row row-link">
              <Link to={`/list?product=${address.query.get("product") ?? ""}&milestone=${m.id}`}>{m.name}</Link>
              <span className="progress-line" aria-hidden="true">
                <span style={{ width: `${all === 0 ? 0 : (m.done / all) * 100}%` }} />
              </span>
              <span className="figures">
                {m.done} of {all} finished
              </span>
              <span className="soft">{m.due_on === null ? "No due date" : `Due ${day(m.due_on)}`}</span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function Report({ state, product, address }: { state: State; product: ProductCard; address: Address }) {
  const milestone = Number(address.query.get("milestone"));
  const days = Number(address.query.get("days")) || 30;
  const path = `/reports/${product.key}?days=${days}${milestone === 0 ? "" : `&milestone=${milestone}`}`;
  const loaded = useSteadyQuery<Day[]>(path);
  const milestones = dataOf(useQuery<ProductDetail>(`/products/${product.key}`))?.milestones ?? [];
  return (
    <>
      <div className="report-choices">
        <ProductSelect state={state} address={address} all={false} />
        <AboutProduct products={state.products} chosen={product.key} />
        <NamedSelect
          label="Milestone"
          options={milestones}
          value={milestone === 0 ? null : milestone}
          empty="Any milestone"
          onChoose={(id) => go(withQuery(address, { milestone: id === null ? null : String(id) }))}
        />
        <SelectBox label="Period" quiet={false} value={days} onPick={(d) => go(withQuery(address, { days: d }))}>
          {PERIODS.map(([d, name]) => (
            <option key={d} value={d}>
              {name}
            </option>
          ))}
        </SelectBox>
        <Link to={`/list?product=${product.key}`} className="button main">
          See the tickets
        </Link>
      </div>
      <When
        of={loaded}
        meanwhile={
          <div className="charts">
            <Skeleton rows={6} height={48} />
            <Skeleton rows={6} height={48} />
          </div>
        }>
        {(list) => (
          <>
            <Summary product={product} days={list} />
            <div className="charts">
              <LineChart title="What is left, in points" days={list} />
              <BarChart title="Finished each week, in points" weeks={weeksOf(list)} />
            </div>
          </>
        )}
      </When>
      <Progress milestones={milestones} address={address} />
    </>
  );
}

export function ReportsPage({ state, address }: { state: State; address: Address }) {
  const built = state.products.filter((p) => p.open + p.done > 0);
  const product = built.find((p) => p.key === address.query.get("product")) ?? built[0];
  if (product === undefined)
    return (
      <main className="page">
        <h1 className="unseen">Reports</h1>
        <p className="gone">Reports appear once a product has tickets.</p>
      </main>
    );
  const query = new URLSearchParams(address.query);
  query.set("product", product.key);
  const settled = { path: address.path, query };
  return (
    <main className="page reports">
      <h1 className="unseen">Reports on {product.name}</h1>
      <Report key={product.key} state={{ ...state, products: built }} product={product} address={settled} />
    </main>
  );
}
