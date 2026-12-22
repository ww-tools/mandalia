// The modules that offer something to put on a page, and the loader that brings in their code. Placed once, inside the
// router. Without it (a test of one view) every slot is simply empty.
import { createContext, useContext, useMemo } from 'react';
import type { ReactNode } from 'react';
import { useResource } from '../api/hooks.ts';
import { useStreamEvents } from '../api/stream.tsx';
import type { ModuleInfo, ModuleUiSlot, StreamMessage } from '../api/types.ts';
import { useNavigate } from '../app/router.tsx';
import { createHostContext } from './host.ts';
import type { HostContext } from './host-context.ts';
import { entryUrl, ModuleLoader } from './loader.ts';
import type { Importer } from './loader.ts';

/** One thing a module contributes to a slot. */
export interface Contribution {
  moduleId: string;
  moduleName: string;
  slot: ModuleUiSlot;
  label: string;
  element: string;
  /** The absolute address of the module's ES module, or an error when the address is not allowed. */
  url: { ok: true; href: string } | { ok: false; message: string };
}

interface ExtensionValue {
  contributions: readonly Contribution[];
  loader: ModuleLoader;
  hostFor: (moduleId: string) => HostContext;
}

const ExtensionContext = createContext<ExtensionValue | null>(null);

function contributionsOf(modules: readonly ModuleInfo[]): Contribution[] {
  const out: Contribution[] = [];
  for (const m of modules) {
    if (!m.enabled) continue;
    for (const ui of m.ui) {
      let url: Contribution['url'];
      try {
        url = { ok: true, href: entryUrl(m.id, ui.entry) };
      } catch (e) {
        url = { ok: false, message: e instanceof Error ? e.message : 'The address is not allowed.' };
      }
      out.push({ moduleId: m.id, moduleName: m.name, slot: ui.slot, label: ui.label, element: ui.element, url });
    }
  }
  return out;
}

export function ExtensionProvider({ children, importer, modules }: { children: ReactNode; importer?: Importer; modules?: readonly ModuleInfo[] }): React.JSX.Element {
  const navigate = useNavigate();
  const listeners = useMemo(() => new Set<(m: StreamMessage) => void>(), []);
  useStreamEvents((m) => {
    listeners.forEach((l) => {
      l(m);
    });
  });
  const { resource } = useResource(async (c, signal) => (await c.call('GET /modules', { query: { limit: 200 }, signal })).items, [], { refreshOn: ['module.'], enabled: modules === undefined });
  const loader = useMemo(() => new ModuleLoader(importer), [importer]);
  const fromKernel = resource.state === 'ready' ? resource.data : undefined;
  const contributions = useMemo(() => contributionsOf(modules ?? fromKernel ?? []), [modules, fromKernel]);
  const value = useMemo<ExtensionValue>(
    () => ({
      contributions,
      loader,
      hostFor: (moduleId) =>
        createHostContext({
          moduleId,
          navigate,
          subscribe: (l) => {
            listeners.add(l);
            return () => {
              listeners.delete(l);
            };
          },
          theme: {
            id: () => document.documentElement.getAttribute('data-pack') ?? '',
            onChange: (handler) => {
              const observer = new MutationObserver(handler);
              observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-pack'] });
              return () => {
                observer.disconnect();
              };
            },
          },
        }),
    }),
    [contributions, loader, navigate, listeners],
  );
  return <ExtensionContext.Provider value={value}>{children}</ExtensionContext.Provider>;
}

const EMPTY: ExtensionValue = {
  contributions: [],
  loader: new ModuleLoader(() => Promise.reject(new Error('no extension provider'))),
  hostFor: () => {
    throw new Error('no extension provider');
  },
};

export function useExtensions(): ExtensionValue {
  return useContext(ExtensionContext) ?? EMPTY;
}

export function useContributions(slot: ModuleUiSlot): readonly Contribution[] {
  const { contributions } = useExtensions();
  return useMemo(() => contributions.filter((c) => c.slot === slot), [contributions, slot]);
}
