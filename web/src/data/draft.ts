import { useEffect, useRef, useState } from "react";

export interface Draft {
  words: string;
  files: File[];
}

/** Opened once, so that what is added is written at once: closing the page a moment later loses nothing. */
let database: Promise<IDBDatabase | undefined> | undefined;

/** For files: IndexedDB keeps them as they are. Where the browser refuses it, they last as long as the page. */
async function kept<T>(work: (store: IDBObjectStore) => IDBRequest<T>): Promise<T | undefined> {
  database ??= new Promise((done) => {
    const opening = indexedDB.open("mandalia", 1);
    opening.onupgradeneeded = () => opening.result.createObjectStore("drafts");
    opening.onerror = () => done(undefined);
    opening.onsuccess = () => done(opening.result);
  });
  const open = await database;
  if (open === undefined) return undefined;
  return new Promise((done) => {
    const transaction = open.transaction("drafts", "readwrite");
    const asked = work(transaction.objectStore("drafts"));
    // Now, not once the page has time for it.
    transaction.commit();
    transaction.oncomplete = () => done(asked.result);
    transaction.onabort = () => done(undefined);
  });
}

/** For words: saved before the next line runs, so that closing the page at once loses nothing. */
function keep(name: string, words: string): void {
  try {
    if (words === "") localStorage.removeItem(name);
    else localStorage.setItem(name, words);
  } catch {
    // Full or refused: the words last as long as the page.
  }
}

function read(name: string): string {
  try {
    return localStorage.getItem(name) ?? "";
  } catch {
    return "";
  }
}

/** What was typed and added but not sent yet, under `name`, also after a reload. Give the component a `key` per name. */
export function useDraft(name: string) {
  const key = `draft/${name}`;
  const [draft, setDraft] = useState<Draft>(() => ({ words: read(key), files: [] }));
  const now = useRef(draft);
  const touched = useRef(false);

  const show = (part: Partial<Draft>): void => {
    now.current = { ...now.current, ...part };
    setDraft(now.current);
  };
  const setWords = (words: string): void => {
    keep(key, words);
    show({ words });
  };
  const setFiles = (files: File[]): void => {
    touched.current = true;
    show({ files });
    void kept<unknown>((store): IDBRequest => (files.length === 0 ? store.delete(key) : store.put(files, key)));
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: read once; `show` only touches refs and state
  useEffect(() => {
    void kept<File[] | undefined>((store) => store.get(key)).then((files) => {
      if (files !== undefined && !touched.current) show({ files });
    });
  }, [key]);

  return {
    ...draft,
    empty: draft.words.trim() === "" && draft.files.length === 0,
    setWords,
    setFiles,
    /** As the calls of docs/api.md take it. */
    form(option?: number): FormData {
      const body = new FormData();
      if (option !== undefined) body.set("option", String(option));
      body.set("words", now.current.words);
      for (const file of now.current.files) body.append("file", file);
      return body;
    },
    clear() {
      setWords("");
      setFiles([]);
    },
  };
}
