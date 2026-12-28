import { type Address, pageFor } from "../data/url.ts";
import { Peony } from "../mark/Peony.tsx";
import { Link } from "../ui/Link.tsx";

const PAGES = [
  ["/", "Home"],
  ["/products", "Products"],
  ["/board", "Board"],
  ["/list", "List"],
  ["/timeline", "Timeline"],
  ["/reports", "Reports"],
  ["/settings", "Settings"],
] as const;

export function TopBar({ address, waiting }: { address: Address; waiting: number }) {
  const here = `/${address.path.split("/")[1] ?? ""}`;
  return (
    <header className="top-bar">
      <Link to="/" className="name" label="mandalia, home">
        <Peony size={42} />
        <span>mandalia</span>
      </Link>
      <nav className="tabs" aria-label="Pages">
        {PAGES.map(([path, name]) => (
          <Link key={path} to={path === "/" ? path : pageFor(address, path)} className="tab" current={here === path}>
            {name}
          </Link>
        ))}
      </nav>
      {waiting > 0 && here !== "/" && (
        <Link to="/" className="needs waiting figures">
          {waiting === 1 ? "One question for you" : `${waiting} questions for you`}
        </Link>
      )}
    </header>
  );
}
