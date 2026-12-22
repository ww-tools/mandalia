// State the frame shares with every view: which project is chosen (the filter applies to the board, Needs you
// and Activity together), whether Activity is shown, and which request is selected on the board.
import { createContext, useCallback, useContext, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { useResource } from '../api/hooks.ts';
import type { Resource } from '../api/hooks.ts';
import type { Id, Project } from '../api/types.ts';
import { usePreferences } from '../theme/preferences.tsx';

interface ShellValue {
  projects: Resource<Project[]>;
  reloadProjects: () => void;
  /** The chosen project's id, or null for all projects. */
  projectFilter: Id | null;
  setProjectFilter: (id: Id | null) => void;
  activityShown: boolean;
  setActivityShown: (shown: boolean) => void;
  /** The request selected on the board; Activity can show only its lines. */
  selectedTicket: Id | null;
  selectTicket: (id: Id | null) => void;
}

const ShellContext = createContext<ShellValue | null>(null);

export function ShellProvider({ children }: { children: ReactNode }): React.JSX.Element {
  const { personal, update } = usePreferences();
  const { resource, reload } = useResource(
    async (c, signal) => (await c.call('GET /projects', { query: { limit: 200 }, signal })).items,
    [],
    { refreshOn: ['project.'] },
  );
  const [projectFilter, setProjectFilterState] = useState<Id | null>(null);
  const [selectedTicket, setSelectedTicket] = useState<Id | null>(null);
  const [shownOverride, setShownOverride] = useState<boolean | null>(null);

  const setProjectFilter = useCallback((id: Id | null) => {
    setProjectFilterState(id);
    setSelectedTicket(null);
  }, []);
  const setActivityShown = useCallback(
    (shown: boolean) => {
      setShownOverride(shown);
      void update({ home: { activity_shown: shown } });
    },
    [update],
  );
  const value = useMemo<ShellValue>(
    () => ({
      projects: resource,
      reloadProjects: reload,
      projectFilter,
      setProjectFilter,
      activityShown: shownOverride ?? personal.home.activity_shown,
      setActivityShown,
      selectedTicket,
      selectTicket: setSelectedTicket,
    }),
    [resource, reload, projectFilter, setProjectFilter, shownOverride, personal.home.activity_shown, setActivityShown, selectedTicket],
  );
  return <ShellContext.Provider value={value}>{children}</ShellContext.Provider>;
}

export function useShell(): ShellValue {
  const v = useContext(ShellContext);
  if (v === null) throw new Error('useShell needs a ShellProvider above it');
  return v;
}
