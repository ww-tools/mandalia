// The state of setup as the page holds it: the latest view from the server, what is running, what went wrong,
// and the few things every page does (work, run steps, wait for a job, go back). The server holds the truth; the
// page reads it again after every action and never trusts what it did itself.
import { useCallback, useEffect, useRef, useState } from 'react';
import { useNavigate } from '../../app/router.tsx';
import { t, tk } from '../../words/index.ts';
import type { WordKey } from '../../words/index.ts';
import { isWizardError } from './client.ts';
import type { FailureKind, WizardApi } from './client.ts';
import { neighbour, pageDef, pageState, stepRecord } from './model.ts';
import type { PageDef, PageId } from './model.ts';
import { problemFromChecks, problemFromError, problemFromJob } from './problems.ts';
import type { Problem } from './problems.ts';
import type { Answers, StepId, StepRecord, WizardView } from './types.ts';

export interface Lost {
  failure: Extract<FailureKind, 'unreachable' | 'signed_out'>;
  /** The computer was asked to restart, so the page waits and carries on by itself. */
  restarting: boolean;
}

type Ending = 'finished' | 'paused';

interface SetupState {
  view: WizardView | null;
  lost: Lost | null;
  busy: WordKey | null;
  problem: Problem | null;
  ending: Ending | null;
  /** Closing for now could not keep what was typed on the page. */
  unsaved: boolean;
}

export interface Controller {
  client: WizardApi;
  view: WizardView;
  page: PageDef;
  busy: WordKey | null;
  problem: Problem | null;
  setProblem: (problem: Problem | null) => void;
  goTo: (id: PageId) => void;
  next: () => void;
  back: () => void;
  /** Runs a task with the buttons quiet, then reads the server again. A page id it returns is opened. */
  work: (label: WordKey, task: () => Promise<PageId | undefined>) => void;
  runSteps: (ids: readonly StepId[]) => Promise<boolean>;
  waitForJob: () => Promise<WizardView | null>;
  save: (answers: Answers) => Promise<void>;
  skip: () => void;
  step: (id: StepId) => StepRecord;
  /** Each page that has a form says how to save it, for closing for now. */
  keepSaver: (save: (() => Promise<void>) | null) => void;
  closeLater: () => void;
  resume: () => void;
  finishSetup: () => void;
  restartNow: () => void;
  /** The page runs its own checks when it opens, and has not yet: it is not empty, only about to start. */
  autoPending: boolean;
  /** What the person has typed on a page, kept while they move between pages. Never a secret. */
  drafts: Map<string, unknown>;
  reload: () => void;
}

interface SetupHook {
  state: SetupState;
  controller: Controller | null;
  pageId: PageId;
  retryConnection: () => void;
}

const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

export function useSetup(client: WizardApi, pollMs: number, pageId: PageId, onFirstView: (view: WizardView) => void): SetupHook {
  const navigate = useNavigate();
  const [view, setView] = useState<WizardView | null>(null);
  const [lost, setLost] = useState<Lost | null>(null);
  const [busy, setBusy] = useState<WordKey | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [ending, setEnding] = useState<Ending | null>(null);
  const [unsaved, setUnsaved] = useState(false);
  const [follow, setFollow] = useState(false);
  const alive = useRef(true);
  const viewRef = useRef<WizardView | null>(null);
  const busyRef = useRef(false);
  const endingRef = useRef<Ending | null>(null);
  const restartingRef = useRef(false);
  const saverRef = useRef<(() => Promise<void>) | null>(null);
  const firstSeen = useRef(false);
  const autoRan = useRef<PageId | null>(null);
  // Looks are numbered, so that a slow answer never goes over a later one.
  const asked = useRef(0);
  const shown = useRef(0);
  const drafts = useRef(new Map<string, unknown>());
  const workRef = useRef<(label: WordKey, task: () => Promise<PageId | undefined>) => void>(() => undefined);
  const runRef = useRef<(ids: readonly StepId[]) => Promise<boolean>>(() => Promise.resolve(false));

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const lose = useCallback((failure: FailureKind): boolean => {
    if (failure !== 'unreachable' && failure !== 'signed_out') return false;
    if (alive.current) setLost({ failure, restarting: restartingRef.current });
    return true;
  }, []);

  const refresh = useCallback(async (): Promise<WizardView | null> => {
    const look = ++asked.current;
    try {
      const next = await client.state();
      if (!alive.current) return null;
      if (look < shown.current) return viewRef.current;
      shown.current = look;
      viewRef.current = next;
      restartingRef.current = false;
      setView(next);
      setLost(null);
      if (!firstSeen.current) {
        firstSeen.current = true;
        if (next.job.running) setFollow(true);
        onFirstView(next);
      }
      return next;
    } catch (error) {
      if (alive.current && !(isWizardError(error) && lose(error.failure))) setProblem(problemFromError(error));
      return null;
    }
  }, [client, lose, onFirstView]);

  const goTo = useCallback(
    (id: PageId): void => {
      setProblem(null);
      navigate(`/setup/${id}`);
    },
    [navigate],
  );

  const fail = useCallback(
    (error: unknown, retry?: () => void): void => {
      if (!alive.current) return;
      if (isWizardError(error) && lose(error.failure)) return;
      setProblem(problemFromError(error, retry));
    },
    [lose],
  );

  const waitForJob = useCallback(async (): Promise<WizardView | null> => {
    for (;;) {
      const v = await refresh();
      if (v === null || !v.job.running || !alive.current) return v;
      await sleep(pollMs);
    }
  }, [refresh, pollMs]);

  const work = useCallback(
    (label: WordKey, task: () => Promise<PageId | undefined>): void => {
      if (busyRef.current || endingRef.current !== null) return;
      busyRef.current = true;
      setBusy(label);
      setProblem(null);
      void (async () => {
        let to: PageId | undefined;
        try {
          to = await task();
        } catch (error) {
          fail(error, () => {
            workRef.current(label, task);
          });
        }
        if (alive.current && endingRef.current === null) await refresh();
        busyRef.current = false;
        if (!alive.current) return;
        setBusy(null);
        if (to !== undefined) goTo(to);
      })();
    },
    [fail, refresh, goTo],
  );

  const runSteps = useCallback(
    async (ids: readonly StepId[]): Promise<boolean> => {
      for (const id of ids) {
        await client.run(id);
        // A lost connection answers null: carrying on with the last view seen would call an unknown result a pass.
        const v = await waitForJob();
        if (v === null) return false;
        if (v.job.error !== '') {
          setProblem(
            problemFromJob(v.job, () => {
              work('setup.busy.checking', async () => {
                await runRef.current(ids);
                return undefined;
              });
            }),
          );
          return false;
        }
        if (stepRecord(v, id).status === 'failed') {
          setProblem(
            problemFromChecks(() => {
              work('setup.busy.checking', async () => {
                await runRef.current(ids);
                return undefined;
              });
            }),
          );
          return false;
        }
      }
      return true;
    },
    [client, waitForJob, work],
  );

  useEffect(() => {
    runRef.current = runSteps;
    workRef.current = work;
  }, [runSteps, work]);

  const save = useCallback((answers: Answers) => client.saveAnswers(answers), [client]);
  const pageDefn = pageDef(pageId);

  // A running step is never cut short by closing the window: when the page opens on one, it follows it.

  useEffect(() => {
    if (!follow || busyRef.current) return;
    setFollow(false);
    work('setup.busy.working', async () => {
      await waitForJob();
      return undefined;
    });
  }, [follow, work, waitForJob]);

  // The pages that only look (checks) run when they open.
  useEffect(() => {
    if (view === null || lost !== null || ending !== null) return;
    if (!pageDefn.auto) {
      autoRan.current = null;
      return;
    }
    if (autoRan.current === pageDefn.id || busyRef.current) return;
    autoRan.current = pageDefn.id;
    if (pageDefn.id !== 'finish' && pageState(view, pageDefn) === 'done') return;
    work('setup.busy.checking', async () => {
      await runSteps(pageDefn.steps);
      return undefined;
    });
  }, [view, lost, ending, pageDefn, work, runSteps]);

  // First look at the server.
  useEffect(() => {
    void refresh();
  }, [refresh]);

  // After a restart is asked for, the page waits for the setup program to come back.
  useEffect(() => {
    if (lost === null || !lost.restarting) return;
    const timer = setInterval(() => {
      void refresh();
    }, Math.max(pollMs, 10));
    return () => {
      clearInterval(timer);
    };
  }, [lost, refresh, pollMs]);

  const keepSaver = useCallback((fn: (() => Promise<void>) | null): void => {
    saverRef.current = fn;
  }, []);

  const closeLater = useCallback((): void => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy('setup.busy.saving');
    void (async () => {
      let kept = true;
      try {
        await saverRef.current?.();
      } catch {
        kept = false;
      }
      busyRef.current = false;
      endingRef.current = 'paused';
      if (!alive.current) return;
      setBusy(null);
      setUnsaved(!kept);
      setEnding('paused');
    })();
  }, []);

  const resume = useCallback((): void => {
    endingRef.current = null;
    setEnding(null);
    setUnsaved(false);
    void refresh();
  }, [refresh]);

  const finishSetup = useCallback((): void => {
    work('setup.busy.closing', async () => {
      await client.finish();
      endingRef.current = 'finished';
      setEnding('finished');
      return undefined;
    });
  }, [work, client]);

  const restartNow = useCallback((): void => {
    work('setup.busy.restarting', async () => {
      try {
        await client.restart();
      } catch (error) {
        // A computer that restarts at once may not answer; any other refusal means setup could not ask.
        if (!isWizardError(error) || error.failure === 'signed_out') throw error;
        if (error.failure !== 'unreachable') {
          setProblem({ happened: t('setup.restart.failed.happened'), means: t('setup.restart.failed.means') });
          return undefined;
        }
      }
      restartingRef.current = true;
      setLost({ failure: 'unreachable', restarting: true });
      return undefined;
    });
  }, [work, client]);

  const retryConnection = useCallback((): void => {
    void refresh();
  }, [refresh]);

  const state: SetupState = { view, lost, busy, problem, ending, unsaved };
  if (view === null) return { state, controller: null, pageId, retryConnection };

  const controller: Controller = {
    client,
    view,
    page: pageDefn,
    busy,
    problem,
    setProblem,
    goTo,
    next: () => {
      if (!busyRef.current) goTo(neighbour(pageId, 1));
    },
    back: () => {
      if (!busyRef.current) goTo(neighbour(pageId, -1));
    },
    work,
    runSteps,
    waitForJob,
    save,
    skip: () => {
      work('setup.busy.skipping', async () => {
        for (const id of pageDefn.steps) await client.skip(id);
        return neighbour(pageId, 1);
      });
    },
    step: (id) => stepRecord(view, id),
    keepSaver,
    closeLater,
    resume,
    finishSetup,
    restartNow,
    drafts: drafts.current,
    reload: retryConnection,
    autoPending: pageDefn.auto && autoRan.current !== pageDefn.id,
  };
  return { state, controller, pageId, retryConnection };
}

export function describeBusy(label: WordKey | null): string {
  return label === null ? '' : tk(label);
}
