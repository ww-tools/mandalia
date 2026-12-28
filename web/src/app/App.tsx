import { useEffect } from "react";
import type { State } from "../api/shapes.ts";
import { dataOf, useQuery } from "../data/cache.ts";
import { connection } from "../data/connection.ts";
import { useStore } from "../data/store.ts";
import { listen } from "../data/stream.ts";
import { type Address, go, renamed, useAddress } from "../data/url.ts";
import { Peony } from "../mark/Peony.tsx";
import { BoardPage } from "../pages/board/BoardPage.tsx";
import { ListPage } from "../pages/board/ListPage.tsx";
import { HomePage } from "../pages/home/HomePage.tsx";
import { PlanPage } from "../pages/plan/PlanPage.tsx";
import { OldProductSettings, ProductPage } from "../pages/product/ProductPage.tsx";
import { ReportsPage } from "../pages/reports/ReportsPage.tsx";
import { SettingsPage } from "../pages/settings/SettingsPage.tsx";
import { SetupPage } from "../pages/setup/SetupPage.tsx";
import { TicketPage } from "../pages/ticket/TicketPage.tsx";
import { TimelinePage } from "../pages/timeline/TimelinePage.tsx";
import { knownHere, useLook } from "../theme/look.ts";
import { Link } from "../ui/Link.tsx";
import { Tips } from "../ui/Tips.tsx";
import { Skeleton } from "../ui/Waiting.tsx";
import { Banner } from "./Banner.tsx";
import { NoticeLine } from "./NoticeLine.tsx";
import { PublishLine } from "./PublishLine.tsx";
import { StatusLine } from "./StatusLine.tsx";
import { TopBar } from "./TopBar.tsx";
import { UpdateLine } from "./UpdateLine.tsx";
import "./app.css";

function Page({ state, address }: { state: State; address: Address }) {
  const [, page = "", id = "", part = ""] = address.path.split("/");
  switch (page) {
    case "":
      return <HomePage state={state} />;
    case "plan":
      return <PlanPage key={id} id={id} state={state} address={address} />;
    case "board":
      return <BoardPage state={state} address={address} />;
    case "list":
      return <ListPage state={state} address={address} />;
    case "timeline":
      return <TimelinePage state={state} address={address} />;
    case "ticket":
      return <TicketPage key={id} ticketKey={decodeURIComponent(id)} state={state} />;
    case "reports":
      return <ReportsPage state={state} address={address} />;
    case "products":
      return <ProductPage productKey={id === "" ? null : decodeURIComponent(id)} part={part} state={state} />;
    case "settings":
      if (id === "products") return <OldProductSettings state={state} address={address} />;
      return <SettingsPage section={id} state={state} address={address} />;
    default:
      return (
        <main className="page">
          <h1>There is no page here.</h1>
          <p className="gone">
            <Link to="/" className="button main">
              Go to Home
            </Link>
          </p>
        </main>
      );
  }
}

function NoSession() {
  return (
    <main className="alone">
      <Peony size={96} />
      <h1>Open mandalia from its shortcut, or run “mandalia open”.</h1>
    </main>
  );
}

export function App() {
  const address = useAddress();
  const link = useStore(connection);
  const loaded = useQuery<State>("/state");
  const state = dataOf(loaded);
  useLook(state?.settings ?? null);
  useEffect(listen, []);
  const moved = state === null ? null : renamed(address, state.products);
  // In place of the old one, or Back would come straight here again.
  useEffect(() => {
    if (moved !== null) go(moved, "replace");
  }, [moved]);

  if (link.kind === "no_session") return <NoSession />;
  if (state === null)
    return (
      <>
        {knownHere() && <TopBar address={address} waiting={0} />}
        <Banner state={null} />
        <main className="page">
          <Skeleton rows={9} height={56} />
        </main>
      </>
    );
  if (!state.settings.setup_done) return <SetupPage state={state} />;
  return (
    <div className="app">
      <TopBar address={address} waiting={state.questions.length} />
      <Banner state={state} />
      <PublishLine now={state.publishing} />
      <UpdateLine now={state.updating} />
      {moved === null && <Page state={state} address={address} />}
      <NoticeLine />
      <StatusLine state={state} />
      <Tips />
    </div>
  );
}
