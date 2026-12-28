import { BackToTop, PageHead } from "../vendor/petal/ui";

export function App() {
  return (
    <main className="page">
      <PageHead title={document.title} />
      <BackToTop />
    </main>
  );
}
