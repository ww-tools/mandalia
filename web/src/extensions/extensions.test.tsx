// Extension slots (spec 05 section 2): a module's custom element is placed in its slot with the host context and the
// slot's attributes; one that cannot be loaded, or throws while loading or drawing, becomes an error card that names the
// module and never breaks the page.
// enforces: spec 05 section 2 (slots, host context, error card), U4 (the card says what happened and has a button)
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { ModuleInfo } from '../api/types.ts';
import { renderApp } from '../test/render.tsx';
import type { HostContext, MandaliaExtensionElement } from './host-context.ts';
import { entryUrl } from './loader.ts';
import type { Importer } from './loader.ts';

type Define = () => void;

/** A stand-in for the browser's dynamic `import()`: a module is a function that defines its elements. */
function importerOf(modules: Record<string, Define>, calls: string[] = []): Importer {
  return (url) => {
    calls.push(url);
    const path = new URL(url).pathname;
    const define = modules[path];
    if (define === undefined) return Promise.reject(new Error(`404 ${path}`));
    define();
    return Promise.resolve({});
  };
}

function moduleOf(id: string, name: string, ui: ModuleInfo['ui']): ModuleInfo {
  return { id, name, version: '1.0.0', enabled: true, state: 'running', ui, permissions: [] };
}

/** The custom element registry lives as long as the page, so a tag is defined once for the whole test file. */
function define(tag: string, make: () => CustomElementConstructor): Define {
  return () => {
    if (customElements.get(tag) === undefined) customElements.define(tag, make());
  };
}

const hosts = new Map<string, HostContext>();

function good(tag: string, text: string): Define {
  return define(
    tag,
    () =>
      class extends HTMLElement implements MandaliaExtensionElement {
        host?: HostContext;
        connectedCallback(): void {
          if (this.host !== undefined) hosts.set(tag, this.host);
          const which = this.getAttribute('ticket-id') ?? this.getAttribute('project-id') ?? this.getAttribute('run-id') ?? '';
          this.textContent = `${text} ${which}`.trim();
        }
      },
  );
}

function throwingOnPlace(tag: string, message: string): Define {
  return define(
    tag,
    () =>
      class extends HTMLElement {
        connectedCallback(): void {
          throw new Error(message);
        }
      },
  );
}

const quiet = (): void => {
  // jsdom reports an extension's uncaught error to the console; the card is what the test looks at.
  vi.spyOn(console, 'error').mockImplementation(() => undefined);
};

describe('slots', () => {
  it('places the module element on the home view with the host context', async () => {
    renderApp({
      at: '/',
      modules: [moduleOf('demo', 'Demo module', [{ slot: 'dashboard.widget', label: 'Demo widget', element: 'x-widget', entry: 'ui/widget.js' }])],
      importer: importerOf({ '/modules/demo/ui/widget.js': good('x-widget', 'Widget says hello') }),
    });
    expect(await screen.findByText('Widget says hello')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Demo widget' })).toBeInTheDocument();
    expect(hosts.get('x-widget')?.apiVersion).toBe('1');
  });

  it('puts a nav entry in the top bar and its full page behind it', async () => {
    const { user } = renderApp({
      at: '/',
      modules: [moduleOf('demo', 'Demo module', [{ slot: 'nav', label: 'Demo page', element: 'x-page', entry: 'ui/page.js' }])],
      importer: importerOf({ '/modules/demo/ui/page.js': good('x-page', 'Full page of the module') }),
    });
    await user.click(await screen.findByRole('button', { name: 'Demo page' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Demo page' })).toBeInTheDocument();
    expect(await screen.findByText('Full page of the module')).toBeInTheDocument();
  });

  it('puts a panel on a request, a project and a run, with ticket-id, project-id and run-id', async () => {
    const importer = importerOf({
      '/modules/demo/ui/t.js': good('x-ticket', 'Ticket panel for'),
      '/modules/demo/ui/p.js': good('x-project', 'Project panel for'),
      '/modules/demo/ui/r.js': good('x-run', 'Run panel for'),
    });
    const modules = [
      moduleOf('demo', 'Demo module', [
        { slot: 'ticket.panel', label: 'Ticket tab', element: 'x-ticket', entry: 'ui/t.js' },
        { slot: 'project.panel', label: 'Project tab', element: 'x-project', entry: 'ui/p.js' },
        { slot: 'run.panel', label: 'Run tab', element: 'x-run', entry: 'ui/r.js' },
      ]),
    ];
    const a = renderApp({ at: '/advanced/tickets/SITE-26', modules, importer });
    expect(await screen.findByText('Ticket panel for SITE-26')).toBeInTheDocument();
    a.unmount();
    const b = renderApp({ at: '/projects/my-site', modules, importer });
    expect(await screen.findByText('Project panel for my-site')).toBeInTheDocument();
    b.unmount();
    const c = renderApp({ at: '/advanced/runs', modules, importer });
    const run = await c.client.call('GET /runs', { query: { limit: 1 } });
    const id = run.items[0]?.id ?? '';
    c.unmount();
    renderApp({ at: `/advanced/runs/${id}`, modules, importer });
    expect(await screen.findByText(`Run panel for ${id}`)).toBeInTheDocument();
  });

  it('adds a section to Settings', async () => {
    const { user } = renderApp({
      at: '/settings/general',
      modules: [moduleOf('demo', 'Demo module', [{ slot: 'settings.section', label: 'Demo settings', element: 'x-settings', entry: 'ui/s.js' }])],
      importer: importerOf({ '/modules/demo/ui/s.js': good('x-settings', 'Settings of the module') }),
    });
    await user.click(await screen.findByRole('link', { name: 'Demo settings' }));
    expect(await screen.findByText('Settings of the module')).toBeInTheDocument();
  });

  it('shows nothing for a module that is off, and nothing when no module has the slot', async () => {
    const calls: string[] = [];
    renderApp({
      at: '/',
      modules: [{ ...moduleOf('demo', 'Demo module', [{ slot: 'dashboard.widget', label: 'Demo widget', element: 'x-off', entry: 'ui/off.js' }]), enabled: false }],
      importer: importerOf({}, calls),
    });
    await screen.findByRole('heading', { name: 'Your requests' });
    expect(screen.queryByRole('heading', { name: 'Demo widget' })).toBeNull();
    expect(calls).toEqual([]);
  });
});

describe('the host context', () => {
  it('reaches the kernel API and the module routes with the window header, and refuses a path that climbs', async () => {
    renderApp({
      at: '/',
      modules: [moduleOf('ctx', 'Context module', [{ slot: 'dashboard.widget', label: 'Context', element: 'x-ctx', entry: 'ui/c.js' }])],
      importer: importerOf({ '/modules/ctx/ui/c.js': good('x-ctx', 'Context ready') }),
    });
    await screen.findByText('Context ready');
    const host = hosts.get('x-ctx');
    expect(host).toBeDefined();
    const seen: { url: string; init: RequestInit | undefined }[] = [];
    const real = globalThis.fetch;
    globalThis.fetch = (input, init) => {
      seen.push({ url: input instanceof Request ? input.url : String(input), init });
      return Promise.resolve(new Response('{}'));
    };
    try {
      await host?.api.fetch('/tickets');
      await host?.module.fetch('/hello', { method: 'POST' });
    } finally {
      globalThis.fetch = real;
    }
    expect(seen.map((s) => s.url)).toEqual(['/api/v1/tickets', '/api/v1/modules/ctx/routes/hello']);
    expect(new Headers(seen[1]?.init?.headers).get('X-Window')).toBe('1');
    expect(new Headers(seen[1]?.init?.headers).get('Idempotency-Key')).not.toBeNull();
    expect(new Headers(seen[0]?.init?.headers).get('Idempotency-Key')).toBeNull();
    expect(() => host?.api.fetch('/../secrets')).toThrow(TypeError);
    expect(() => host?.api.fetch('//evil.example/x')).toThrow(TypeError);
  });

  it('delivers events by kind prefix, opens pages, and reports a theme change', async () => {
    const { kernel } = renderApp({
      at: '/',
      stream: true,
      modules: [moduleOf('ev', 'Events module', [{ slot: 'dashboard.widget', label: 'Events', element: 'x-ev', entry: 'ui/e.js' }])],
      importer: importerOf({ '/modules/ev/ui/e.js': good('x-ev', 'Events ready') }),
    });
    await screen.findByText('Events ready');
    const host = hosts.get('x-ev');
    const got: string[] = [];
    const stop = host?.events.subscribe(['ticket.'], (e) => got.push(e.kind));
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.path === '/stream')).toBe(true);
    });
    kernel.audit('config.changed', 'config', 'Not for this module');
    kernel.audit('ticket.created', 'SITE-1', 'A request');
    await waitFor(() => {
      expect(got).toEqual(['ticket.created']);
    });
    stop?.();
    kernel.audit('ticket.published', 'SITE-1', 'Done');
    await new Promise((r) => setTimeout(r, 50));
    expect(got).toEqual(['ticket.created']);

    const themes: string[] = [];
    const off = host?.theme.onChange((id) => themes.push(id));
    document.documentElement.setAttribute('data-pack', 'plum-and-blush-day');
    await waitFor(() => {
      expect(themes).toEqual(['plum-and-blush-day']);
    });
    expect(host?.theme.id).toBe('plum-and-blush-day');
    off?.();
    host?.navigate('/projects');
    expect(await screen.findByRole('heading', { name: 'Projects' })).toBeInTheDocument();
  });
});

describe('an extension that fails', () => {
  it('is replaced by a card naming the module when its code cannot be loaded, and the page stays', async () => {
    renderApp({
      at: '/',
      modules: [moduleOf('lost', 'Lost module', [{ slot: 'dashboard.widget', label: 'Lost widget', element: 'x-lost', entry: 'ui/missing.js' }])],
      importer: importerOf({}),
    });
    const card = await screen.findByRole('alert');
    expect(within(card).getByRole('heading', { name: 'The module Lost module stopped' })).toBeInTheDocument();
    expect(within(card).getByText(/The rest of mandalia works as usual/)).toBeInTheDocument();
    expect(within(card).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Your requests' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Pause all work' })).toBeInTheDocument();
  });

  it('is replaced by a card when the module did not define its element', async () => {
    renderApp({
      at: '/',
      modules: [moduleOf('empty', 'Empty module', [{ slot: 'dashboard.widget', label: 'Empty', element: 'x-never-defined', entry: 'ui/e.js' }])],
      importer: importerOf({ '/modules/empty/ui/e.js': () => undefined }),
    });
    const card = await screen.findByRole('alert');
    expect(within(card).getByRole('heading', { name: 'The module Empty module stopped' })).toBeInTheDocument();
    expect(within(card).getByText(/did not define <x-never-defined>/)).toBeInTheDocument();
  });

  it('is replaced by a card when its element throws while it is drawn, and another module still shows', async () => {
    quiet();
    renderApp({
      at: '/',
      modules: [
        moduleOf('bad', 'Bad module', [{ slot: 'dashboard.widget', label: 'Bad widget', element: 'x-bad', entry: 'ui/bad.js' }]),
        moduleOf('fine', 'Fine module', [{ slot: 'dashboard.widget', label: 'Fine widget', element: 'x-fine', entry: 'ui/fine.js' }]),
      ],
      importer: importerOf({
        '/modules/bad/ui/bad.js': throwingOnPlace('x-bad', 'it broke while drawing'),
        '/modules/fine/ui/fine.js': good('x-fine', 'Fine widget is fine'),
      }),
    });
    const card = await screen.findByRole('alert');
    expect(within(card).getByRole('heading', { name: 'The module Bad module stopped' })).toBeInTheDocument();
    await within(card).findByText('it broke while drawing');
    expect(await screen.findByText('Fine widget is fine')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Your requests' })).toBeInTheDocument();
  });

  it('is replaced by a card when the host property setter throws', async () => {
    quiet();
    renderApp({
      at: '/',
      modules: [moduleOf('picky', 'Picky module', [{ slot: 'dashboard.widget', label: 'Picky', element: 'x-picky', entry: 'ui/p.js' }])],
      importer: importerOf({
        '/modules/picky/ui/p.js': define(
          'x-picky',
          () =>
            class extends HTMLElement {
              set host(_value: HostContext) {
                throw new Error('no host for me');
              }
            },
        ),
      }),
    });
    const card = await screen.findByRole('alert');
    await within(card).findByText('no host for me');
    expect(screen.getByRole('heading', { name: 'The module Picky module stopped' })).toBeInTheDocument();
  });

  it('is replaced by a card when it throws later, from its own file', async () => {
    quiet();
    renderApp({
      at: '/',
      modules: [moduleOf('late', 'Late module', [{ slot: 'dashboard.widget', label: 'Late', element: 'x-late', entry: 'ui/l.js' }])],
      importer: importerOf({ '/modules/late/ui/l.js': good('x-late', 'Late is fine at first') }),
    });
    await screen.findByText('Late is fine at first');
    const url = entryUrl('late', 'ui/l.js');
    window.dispatchEvent(new ErrorEvent('error', { message: 'it fell over later', filename: url, error: new Error('it fell over later') }));
    const card = await screen.findByRole('alert');
    expect(within(card).getByRole('heading', { name: 'The module Late module stopped' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Your requests' })).toBeInTheDocument();
  });

  it('does not blame a module for an error that came from somewhere else', async () => {
    renderApp({
      at: '/',
      modules: [moduleOf('calm', 'Calm module', [{ slot: 'dashboard.widget', label: 'Calm', element: 'x-calm', entry: 'ui/c.js' }])],
      importer: importerOf({ '/modules/calm/ui/c.js': good('x-calm', 'Calm is calm') }),
    });
    await screen.findByText('Calm is calm');
    window.dispatchEvent(new ErrorEvent('error', { message: 'elsewhere', filename: 'http://localhost:3000/assets/other.js', error: new Error('elsewhere') }));
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('tries again from the card, and loads the module afresh', async () => {
    const calls: string[] = [];
    let healthy = false;
    const importer: Importer = (url) => {
      calls.push(url);
      if (!healthy) return Promise.reject(new Error('the server was down'));
      good('x-retry', 'Retry worked')();
      return Promise.resolve({});
    };
    const { user } = renderApp({
      at: '/',
      modules: [moduleOf('retry', 'Retry module', [{ slot: 'dashboard.widget', label: 'Retry', element: 'x-retry', entry: 'ui/r.js' }])],
      importer,
    });
    await screen.findByRole('alert');
    healthy = true;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Retry worked')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(calls).toHaveLength(2);
  });

  it('refuses a module whose entry is on another origin, and never imports it', async () => {
    const calls: string[] = [];
    renderApp({
      at: '/',
      modules: [moduleOf('far', 'Far module', [{ slot: 'dashboard.widget', label: 'Far', element: 'x-far', entry: 'https://evil.example/x.js' }])],
      importer: importerOf({}, calls),
    });
    const card = await screen.findByRole('alert');
    await within(card).findByText(/on another origin/);
    expect(calls).toEqual([]);
  });
});

describe('entry addresses', () => {
  it('are read against the module, on the kernel origin', () => {
    expect(entryUrl('demo', 'ui/a.js', 'http://localhost:3000/#/')).toBe('http://localhost:3000/modules/demo/ui/a.js');
    expect(entryUrl('demo', '/modules/demo/ui/a.js', 'http://localhost:3000/')).toBe('http://localhost:3000/modules/demo/ui/a.js');
    expect(() => entryUrl('demo', '//evil.example/a.js', 'http://localhost:3000/')).toThrow(/another origin/);
  });
});
