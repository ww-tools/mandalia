// The top of every page: Petal's TopBar with mandalia's pages, its peony and what waits for the person.
import { useLayoutEffect, useState } from "react";
import { createPortal } from "react-dom";
import { Link, TopBar } from "../../../vendor/petal/ui";
import { type Address, go, pageFor } from "../data/url.ts";
import { Peony } from "../mark/Peony.tsx";
import { useUnderLine } from "./under.tsx";

const PAGES = [
  ["/", "Home"],
  ["/products", "Products"],
  ["/board", "Board"],
  ["/list", "List"],
  ["/timeline", "Timeline"],
  ["/reports", "Reports"],
  ["/settings", "Settings"],
] as const;

export function Top({ address, waiting }: { address: Address; waiting: number }) {
  const here = `/${address.path.split("/")[1] ?? ""}`;
  // TopBar takes the product's name as words only, so the mark is put beside them.
  const [name, setName] = useState<Element | null>(null);
  useLayoutEffect(() => setName(document.querySelector(".top-name")), []);
  const under = useUnderLine();
  return (
    <>
      <TopBar
        name="mandalia"
        go={go}
        under={under}
        pages={PAGES.map(([path, words]) => ({ href: path === "/" ? path : pageFor(address, path), name: words, current: here === path }))}>
        {waiting > 0 && here !== "/" && (
          <Link go={go} href="/" className="needs waiting figures">
            {waiting === 1 ? "One question for you" : `${waiting} questions for you`}
          </Link>
        )}
      </TopBar>
      {name !== null && createPortal(<Peony size={36} />, name)}
    </>
  );
}
