# mandalia web interface

React, Vite and TypeScript (strict), with plain CSS on custom properties. No CSS framework, component library,
icon font or state library. Node runs only in a container: nothing here runs on the host.

## Commands

All from the repository root. `fetch`, `lock` and `pull-browsers` need the network; the rest do not. `./check` runs `fetch` and `check` itself (also with `--fast`), and in full `audit` and `browser` as well.

    sh build/web.sh fetch              install exactly what package-lock.json says (npm ci, no scripts)
    sh build/web.sh check              gen check, typecheck (app and browser tests), lint, string lints, unit tests, production build -> web/dist
    sh build/web.sh browser [args]     build, then the browser tests in WebKit and Chromium (see below); args go to playwright, e.g. -g layout --project=webkit
    sh build/web.sh pull-browsers      docker pull of the pinned Playwright image (network)
    sh build/web.sh run -- <command>   any command, e.g. run -- npx vitest run src/views/home
    sh build/web.sh serve [port]       the built bundle and the mock kernel on http://localhost:5180 (needs a check first)
    sh build/web.sh lock               rewrite package-lock.json from package.json (network)

`build/web.ps1` takes the same stages (`lock`, `fetch`, `check`, `run`, `serve`, `browser`). Dependencies live in the named volume `mandalia-web-node-modules`. Inside
`run --`, these are useful: `npx tsc --noEmit`, `npx eslint src/views/home`, `npx vitest run <path>`,
`node scripts/lint-all.mjs [words|reading|colours|jsx]`, `npm run gen` (regenerate themes, golden files, licences).

To look at a view without a kernel: `sh build/web.sh serve`, then open `http://localhost:5180/?scenario=busy`
(`default`, `empty`, `busy`, `firstRun`, `paused`, `kernelDown`, `error:<code>` for every error code, and more:
`src/api/mock/scenarios.ts`). Under `npm run dev` the page is answered by the mock in the browser itself:
`?mock=<scenario>`, and `window.__mock` is the kernel to poke at.

## Browser tests

`sh build/web.sh browser` builds the bundle, then runs `browser/*.spec.ts` in the official Playwright image, pinned by digest in
`build/web.sh` (`mcr.microsoft.com/playwright:v1.66.1-noble`, the same version as `@playwright/test` in package.json), with the network
off. The browsers are the image's own WebKit and Chromium; nothing else downloads one. The server is `scripts/serve-mock.mjs`: the built
bundle, the mock kernel and the mock setup server, with `/__reset?scenario=` and `/__play` for the tests only.

Tests run side by side and in any order. Each worker has a server of its own (ports from 5181), so a reset in one test
cannot reach another. The number of workers comes from the container's processors and free memory, at most 6
(`scripts/workers.ts`); `MANDALIA_BROWSER_WORKERS=1 sh build/web.sh browser` sets it.

- `no-terminal.spec.ts`: spec 11-app section 7, from an empty install through Simple views only: add the example project, type a request, answer a question, Start, see it published, Undo this change, add and remove a credential, change a setting, pause and resume.
- `setup.spec.ts`: the setup pages from Welcome to Finish.
- `a11y.spec.ts`: axe (WCAG 2.1 A and AA) on every main view in each of the six colour sets, by day and by lamplight.
- `layout.spec.ts`: every main view and setup page at 800 by 600, in each typeface pair and word size: nothing clipped, nothing overlapping, no control under 44 px, no sideways scroll.
- `kit.ts`: the helpers (a fresh kernel, the person's look, the layout checks).

## Folder map

    index.html, mark-test.html     the app page; a test page for the mark at small sizes
    themes/                        the 12 colour packs (TOML), base.css (token layer), expected/ (golden output), README.md (the format)
    browser/                       Playwright tests (WebKit and Chromium), run by `sh build/web.sh browser`
    extension-types/               the published types file for module authors (generated)
    CONTRACT.md                    what the Rust side must serve (generated from contract-notes.md and the sources)
    contract-notes.md              the decisions, written by hand
    scripts/                       gen-*.mjs (generated files), lint-*.mjs (string lints and their fixtures), serve-mock.mjs
    src/main.tsx                   starts the app (the mock only under `vite dev`)
    src/app/                       the frame: App, router, routes.ts (registry), TopBar, StatusLine, Banners, status, shell, Greeting;
                                   controls.ts is the parity seed (every control that changes something, with its call)
    src/views/<name>/index.tsx     one folder per view: home, request, projects, settings, advanced, setup. Each exports `routes`.
    src/extensions/                the loader, the slot component, the host context, the module page, and their tests (spec 05 section 2)
    src/ui/                        shared primitives and their CSS (ui.css); import from ui/index.ts
    src/words/                     the one words table: one file per view, merged in table.ts; index.ts is the API
    src/api/                       types.ts (the contract), errors.ts, client.ts, hooks.ts, stream.tsx, context.tsx
    src/api/mock/                  the mock kernel; handlers/ has one file per view and registry.ts lists them
    src/theme/                     compile.ts (pack to CSS, contrast), packs.ts, apply.ts, preferences.tsx
    src/format/                    times, dates, money, greeting period (useFormat)
    src/mark/, src/signs/          the peony and the drawn signs (README.md in mark/ records the small-size decision)
    src/fonts/, src/about/         bundled faces (never fetched) and their licences (generated)
    src/styles/global.css          the page and the frame; ui/ui.css is the primitives
    src/test/                      setup.ts and render.tsx (renderApp, renderWithApi, mockClient)

## Working on a view

A view owns `src/views/<yours>/`, `src/words/<yours>.ts` and `src/api/mock/handlers/<yours>.ts`. Shared files (`api/types.ts`, `ui/`, `app/`) are changed for everyone, with tests; a new endpoint goes in `types.ts`, the mock, `app/controls.ts` (if it changes something) and gets a line in `contract-notes.md`. Run `npm run gen` after.

1. **Routes.** Export `routes: readonly RouteDef[]` from `views/<yours>/index.tsx`. A route is
   `{ path, title, component, frame?, level? }`. `path` may have `:params` and end in `/*`. `title` is a key of the
   words table. `frame: 'bare'` has no top bar or status line (setup uses it). The frame lists your routes in
   `app/routes.ts`; you do not edit that. Read the route with `useParams()`, `useQuery()`, `useNavigate()`, `<Link to>`.
2. **Words.** Add keys to your words file, each starting with its prefix (`home.`, `request.`, `projects.`, `settings.`,
   `advanced.`, `setup.`). Mark a string `s('...')` (Simple) or `adv('...')` (Advanced, where the engine's words are
   allowed). Use `{placeholders}` and `.one` / `.other` pairs. In components: `const { t, tn } = useWords();`
   `t('home.need.approve')`, `t('home.need.on_project', { project })`, `tn('home.need.title', n)` (fills `{n}`,
   `{n_word}`, `{N_word}`). No other text is written in a component: not as a child, not in `aria-label`,
   `placeholder`, `title` or `alt`. The key list is typed, so a wrong key or a missing placeholder does not compile.
   Data that carries a key (an error code, a section id) uses `tk(key)`.
3. **Mock handlers.** The first version of your endpoints already exists in `api/mock/handlers/<yours>.ts`. Change it
   and add to it freely: `route('GET /thing/{id}', (req, kernel) => ...)`, return the typed response, or `fail(status,
   code, message)`. The state is `kernel.state` (typed in `mock/state.ts`; your own bag is `kernel.state.ext`).
   Call `kernel.audit(kind, stream, summary)` for what a real kernel would put on the event stream. The list of
   files is `handlers/registry.ts`; you do not edit it. Seed data is `mock/seed.ts` (shared; ask in your report).
4. **Data.** `useResource((client, signal) => client.call('GET /x', { signal }), [deps], { refreshOn: ['ticket.'] })`
   gives `{ resource, reload }`, where `resource` is `loading`, `ready` (`data`, `reloading`) or `error`. `useAction(
   (client, ...args) => client.call(...))` gives `{ action, run, reset }`. `useStreamEvents(handler)`, `useConnection()`,
   `useStatus()` (counts, usage, pause, resume), `useShell()` (projects, project filter, selected request, Activity shown),
   `usePreferences()` (personal, update), `useFormat()` (time, date, since, money).
5. **Primitives.** `import { Button, Field, Choice, RuledList, Entry, Tabs, Dialog, ConfirmDialog, EmptyState, ErrorState,
   Loading, Meter, FolderList, MaskedField } from '../../ui/index.ts'`. Their props are documented in the source.
6. **Tests.** Next to your code, `*.test.tsx`. `renderApp({ at: '/', scenario: 'empty', routes })` renders the frame;
   `renderWithApi(<Thing />)` renders one component against the mock. Test every state: ready, empty, error (use
   `scenario: 'error:server_error'` or `kernel.failNext('GET', '/tickets', 'server_error', 500)`), and the keyboard.
   Put `// enforces: U4, U5` lines at the top naming the spec rules the file checks. What needs a real layout engine (sizes, clipping,
   contrast, focus) goes in `browser/`, not in jsdom.
7. **Extensions.** `<ExtensionSlot slot="ticket.panel" attributes={{ 'ticket-id': id }} headings />` puts what modules contribute on a page;
   it draws nothing when there is none. Never write a module's words or markup in a component.

## Ten conventions

1. All text is in `src/words/`; Simple strings use only the words of spec 11-app section 2 and have at most 25 words a sentence.
2. Every empty screen says what to do first and has one button. Every error says what happened, what it means, and has a fix button.
3. A question is answered with buttons; the recommended one is the main button and says "Recommended".
4. State is a drawn sign plus words (`<Entry state="stuck">` writes "Stuck"), never colour alone.
5. Only `--ui-*` custom properties in `src/**/*.css`: no hex, `rgb()`, font family, pixel radius, shadow or gradient (lint).
6. No cards, shadows, gradients, pills, badges, emoji or decorative icons. Ruled lines; square corners except buttons and fields.
7. Buttons are borderless, at least 44 px, and highlight on hover; focus is a 2 px ring that is never removed.
8. A destructive step asks once, in a `ConfirmDialog` that says what is lost, with the safe choice first and focused.
9. TypeScript strict: no `any`, no `!`, no floating promise; a `switch` over a union lists every case, and has no `default`.
10. Advanced is a set of views, not a mode: a route with `level: 'advanced'`; nothing about it changes the Simple views.

See `CONTRACT.md` for what the kernel must serve (decisions first, then every endpoint and every field), and `themes/README.md` for the pack format.
