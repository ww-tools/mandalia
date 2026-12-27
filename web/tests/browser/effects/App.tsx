// Takes the place of src/App.tsx in a copy of the template, for effects.spec.ts: the shared parts, one group per address.
// It is not part of mandalia's own pages, and "./ui" is the template's.
import { type ReactNode, useState } from "react";
import { Avatars } from "./ui/Avatars";
import { Band } from "./ui/Band";
import { Carousel } from "./ui/Carousel";
import { Count } from "./ui/Count";
import { Entrance } from "./ui/Entrance";
import { shine } from "./ui/light";
import { Opening } from "./ui/Opening";
import { Reveal } from "./ui/Reveal";
import { Rolling } from "./ui/Rolling";

const people = ["Ada Lovelace", "Grace Hopper", "Alan Turing", "Edsger Dijkstra"].map((name) => ({ id: name, name }));
const recipes = ["Bread", "Soup", "Cake"].map((title) => ({ title, steps: Array.from({ length: 8 }, (_, i) => `Step ${i + 1} of ${title}`) }));
const rows = Array.from({ length: 200 }, (_, i) => i);

function Numbers() {
  const [value, setValue] = useState(5);
  return (
    <div className="stack">
      <p id="number">
        <Rolling value={value} />
      </p>
      <p>
        <Count value={value} label="things" />
      </p>
      <div className="nest buttons" style={{ width: "max-content" }}>
        <button type="button" className="button" onClick={() => setValue(value + 1)}>
          More
        </button>
      </div>
      <button type="button" className="button" onClick={() => setValue(value - 1)}>
        Less
      </button>
    </div>
  );
}

function Checked() {
  const [result, setResult] = useState<string>();
  return (
    <div className="stack">
      <Reveal result={result} checking="Checking your answer" />
      <button type="button" className="button" onClick={() => setResult("Right, well done")}>
        Check
      </button>
    </div>
  );
}

function View() {
  const [shown, setShown] = useState(false);
  return (
    <div id="view" className="stack">
      <button type="button" className="button" onClick={() => setShown(true)}>
        Show the view
      </button>
      {shown && (
        <Entrance view="effects">
          {rows.slice(0, 7).map((row) => (
            <p key={row}>Part {row + 1}</p>
          ))}
        </Entrance>
      )}
    </div>
  );
}

const views: Record<string, () => ReactNode> = {
  numbers: () => <Numbers />,
  result: () => <Checked />,
  view: () => <View />,
  cards: () => (
    <Opening
      name="recipe"
      label="Recipes"
      items={recipes}
      id={(recipe) => recipe.title}
      title={(recipe) => recipe.title}
      card={(recipe) => <span className="soft">{recipe.steps.length} steps</span>}
      page={(recipe) => recipe.steps.map((step) => <p key={step}>{step}</p>)}
    />
  ),
  people: () => <Avatars label="Who is in" people={people} />,
  slides: () => (
    <Carousel label="Recipes" items={recipes} id={(recipe) => recipe.title} name={(recipe) => recipe.title}>
      {(recipe) => <p>{recipe.title}</p>}
    </Carousel>
  ),
  band: () => (
    <Band label="Counts">
      {rows.map((row) => (
        <p key={row}>
          <Count value={row} label="things" />
        </p>
      ))}
    </Band>
  ),
  light: () => (
    <div className="stack">
      <button type="button" className="button" onClick={() => shine("lamplight")}>
        Lamplight
      </button>
      <button type="button" className="button" onClick={() => shine("day")}>
        Day
      </button>
    </div>
  ),
};

export function App() {
  const view = views[new URLSearchParams(location.search).get("show") ?? ""];
  return <main className="page">{view?.()}</main>;
}
