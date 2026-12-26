import { API, call } from "../api/client.ts";
import type { State, StreamMessage, Topic } from "../api/shapes.ts";
import { refresh, refreshAll } from "./cache.ts";
import { noticeAnswer, noticeFailure } from "./connection.ts";

const GATHER_MS = 200;
const FIRST_RETRY_MS = 1000;
const LONGEST_RETRY_MS = 15_000;

const TOPICS: ReadonlySet<string> = new Set<Topic>(["state", "tickets", "plan", "attempt"]);

function topicOf(data: unknown): Topic | null {
  if (typeof data !== "string") return null;
  try {
    const message = JSON.parse(data) as StreamMessage;
    return TOPICS.has(message.topic) ? message.topic : null;
  } catch {
    return null;
  }
}

/** Listens to the engine for as long as the page is open. Returns how to stop. */
export function listen(): () => void {
  let source: EventSource | null = null;
  let retry = FIRST_RETRY_MS;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let gathering: ReturnType<typeof setTimeout> | undefined;
  let dropped = false;
  let stopped = false;
  const waiting = new Set<Topic>();

  const flush = (): void => {
    gathering = undefined;
    const topics = [...waiting];
    waiting.clear();
    refresh(topics);
  };

  const connect = (): void => {
    if (stopped) return;
    source = new EventSource(`${API}/stream`);
    source.onopen = () => {
      retry = FIRST_RETRY_MS;
      noticeAnswer();
      // Whatever was said while nobody listened is lost, so ask for everything again.
      if (dropped) refreshAll();
      dropped = false;
    };
    source.onmessage = (event) => {
      const topic = topicOf(event.data);
      if (topic === null) return;
      waiting.add(topic);
      gathering ??= setTimeout(flush, GATHER_MS);
    };
    source.onerror = () => {
      source?.close();
      dropped = true;
      // A closed stream does not say why. An ordinary call does.
      call<State>("GET", "/state").catch(noticeFailure);
      timer = setTimeout(connect, retry);
      retry = Math.min(retry * 2, LONGEST_RETRY_MS);
    };
  };

  connect();
  return () => {
    stopped = true;
    clearTimeout(timer);
    clearTimeout(gathering);
    source?.close();
  };
}
