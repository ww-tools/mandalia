import { type ClipboardEvent, type DragEvent, useEffect, useRef, useState } from "react";
import { Button, Field, Form } from "../../../vendor/petal/ui";
import type { useDraft } from "../data/draft.ts";
import { fileSize, isPicture } from "../words/files.ts";
import "./reply.css";

const MOST = 10;
const LARGEST = 20_000_000;

function Small({ file }: { file: File }) {
  const [url, setUrl] = useState("");
  useEffect(() => {
    const made = URL.createObjectURL(file);
    setUrl(made);
    return () => URL.revokeObjectURL(made);
  }, [file]);
  return url === "" ? null : <img src={url} alt={file.name} />;
}

interface Props {
  draft: ReturnType<typeof useDraft>;
  label: string;
  /** The words on the button. */
  send: string;
  kind?: "main" | "second";
  onSend: (body: FormData) => Promise<unknown>;
}

/** A box to write in that also takes files: chosen, dropped on it or pasted. */
export function Reply({ draft, label, send, kind = "second", onSend }: Props) {
  const input = useRef<HTMLInputElement>(null);
  const [left, setLeft] = useState("");
  const [over, setOver] = useState(false);

  const add = (more: readonly File[]): void => {
    const files = [...draft.files];
    const why: string[] = [];
    for (const file of more) {
      if (file.size > LARGEST) why.push(`${file.name} was not added: a file can be at most 20 MB, and it is ${fileSize(file.size)}.`);
      else if (files.length >= MOST) why.push(`${file.name} was not added: at most ${MOST} files can be sent at once.`);
      else files.push(file);
    }
    setLeft(why.join(" "));
    draft.setFiles(files);
  };
  const paste = (event: ClipboardEvent): void => {
    const pasted = [...event.clipboardData.files];
    // What is copied out of a document comes as words and as a picture of them: then the words are meant.
    if (pasted.length === 0 || (event.clipboardData.getData("text/plain") !== "" && pasted.every((f) => isPicture(f.type)))) return;
    event.preventDefault();
    // Every pasted picture is called "image.png".
    let n = draft.files.filter((f) => f.name.startsWith("pasted picture")).length;
    add(pasted.map((f) => (/^image\.\w+$/.test(f.name) ? new File([f], `pasted picture ${++n}${f.name.slice(5)}`, { type: f.type }) : f)));
  };
  const carriesFiles = (event: DragEvent): boolean => event.dataTransfer.types.includes("Files");

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: dropping and pasting are extra ways; "Add files" does the same by keyboard
    <div
      className="reply"
      data-over={over || undefined}
      onPaste={paste}
      onDragOver={(event) => {
        if (!carriesFiles(event)) return;
        event.preventDefault();
        setOver(true);
      }}
      onDragLeave={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setOver(false);
      }}
      onDrop={(event) => {
        if (!carriesFiles(event)) return;
        event.preventDefault();
        setOver(false);
        add([...event.dataTransfer.files]);
      }}>
      <Form
        send={send}
        kind={kind}
        onSend={async () => {
          if (draft.empty) return "Write something or add a file first.";
          await onSend(draft.form());
          draft.clear();
          setLeft("");
          return undefined;
        }}>
        <Field long label={label} value={draft.words} onChange={draft.setWords} />
        {draft.files.length > 0 && (
          <ul className="reply-files">
            {draft.files.map((file, n) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: two files may be alike in every way
              <li key={`${n}-${file.name}`}>
                {isPicture(file.type) ? <Small file={file} /> : <span className="reply-name">{file.name}</span>}
                <span className="soft small">{fileSize(file.size)}</span>
                <Button kind="bare" label={`Remove ${file.name}`} onPress={() => draft.setFiles(draft.files.filter((_, i) => i !== n))}>
                  Remove
                </Button>
              </li>
            ))}
          </ul>
        )}
        <div className="across">
          <Button onPress={() => input.current?.click()}>Add files</Button>
          <span className="soft small">or drop or paste them here</span>
          <input
            ref={input}
            type="file"
            multiple
            hidden
            aria-label="Add files"
            onChange={(event) => {
              add([...(event.target.files ?? [])]);
              event.target.value = "";
            }}
          />
        </div>
        <p className="small needs" role="status">
          {left}
        </p>
      </Form>
    </div>
  );
}
