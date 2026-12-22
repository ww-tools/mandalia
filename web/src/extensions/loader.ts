// Loads the ES module that defines an extension's custom element. One load per entry address for the life of the
// page; a failed load is remembered too, until `forget` is called (the error card's Try again).
export type Importer = (url: string) => Promise<unknown>;

/** The real importer. Vite must not try to bundle an address that is only known at run time. */
export const browserImporter: Importer = (url) => import(/* @vite-ignore */ url);

export class ExtensionLoadError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ExtensionLoadError';
  }
}

/**
 * Where a module's entry lives: relative to the module's own address on this origin (`/modules/<id>/`). An address on
 * another origin is refused, so a module list can never make the page run code from somewhere else.
 */
export function entryUrl(moduleId: string, entry: string, base: string = window.location.href): string {
  const own = new URL(`/modules/${encodeURIComponent(moduleId)}/`, base);
  const url = new URL(entry, own);
  if (url.origin !== own.origin) throw new ExtensionLoadError(`The entry ${entry} is on another origin.`);
  return url.href;
}

export class ModuleLoader {
  private readonly cache = new Map<string, Promise<void>>();
  private readonly importer: Importer;

  constructor(importer: Importer = browserImporter) {
    this.importer = importer;
  }

  /** Loads the module at `url` and checks that it defined `element`. */
  load(url: string, element: string): Promise<void> {
    const key = `${url}#${element}`;
    const known = this.cache.get(key);
    if (known !== undefined) return known;
    const loading = this.importer(url).then(() => {
      // A module defines its element while it is evaluated, so it is there once the import has finished.
      if (customElements.get(element) === undefined) throw new ExtensionLoadError(`The module did not define <${element}>.`);
    });
    this.cache.set(key, loading);
    return loading;
  }

  forget(url: string, element: string): void {
    this.cache.delete(`${url}#${element}`);
  }
}
