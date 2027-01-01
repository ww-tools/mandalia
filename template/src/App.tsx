import { BackToTop, PageHead } from "petal";

export function App() {
  return (
    <main className="page">
      <PageHead title={document.title} />
      <BackToTop />
    </main>
  );
}
