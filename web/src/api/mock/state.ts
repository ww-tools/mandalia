// The mock kernel's in-memory state. Deterministic: a fixed clock, ids counted from fixed starts.
import type {
  ActivityLine,
  AuditEvent,
  BackupInfo,
  Banner,
  ConfigHistoryEntry,
  ConfigSchema,
  ConfigValue,
  Draft,
  Id,
  Incident,
  ModuleInfo,
  NeedsYouItem,
  OnboardProposal,
  Personal,
  Project,
  RunDetail,
  ScheduleInfo,
  SecretInfo,
  ServiceInfo,
  SetupState,
  TicketDetail,
  UpgradeState,
  UsageMeter,
  Worker,
} from '../types.ts';

/** The moment the mock treats as now. A Monday afternoon, as in the drawing (15:04). */
export const MOCK_NOW = '2026-12-21T15:04:00.000Z';

export interface MockState {
  now: Date;
  paused: boolean;
  firstRun: boolean;
  instance: { name: string; version: string; engine_digest: string; settings_fingerprint: string };
  projects: Project[];
  tickets: TicketDetail[];
  needsYou: NeedsYouItem[];
  activity: ActivityLine[];
  drafts: Map<Id, Draft>;
  onboard: Map<Id, OnboardProposal>;
  manifests: Map<Id, { text: string; version: number }>;
  config: { schema: ConfigSchema; version: number; values: Record<string, ConfigValue>; locked: Record<string, string>; history: ConfigHistoryEntry[] };
  personal: Personal;
  secrets: SecretInfo[];
  /** Names whose stored value would fail a test. The value itself is never kept. */
  badSecrets: Set<string>;
  setup: SetupState;
  runs: RunDetail[];
  services: ServiceInfo[];
  schedules: ScheduleInfo[];
  incidents: Incident[];
  workers: Worker[];
  modules: ModuleInfo[];
  backups: BackupInfo[];
  upgrade: UpgradeState;
  usage: UsageMeter[];
  spending: { spent: number; limit: number | null; currency: string };
  banners: Banner[];
  events: AuditEvent[];
  seq: number;
  counters: Map<string, number>;
  /** A bag for a view's own handler state: `state.ext.get('mine') ?? ...`. Keeps `MockState` unchanged. */
  ext: Map<string, unknown>;
}

export function nextId(state: MockState, prefix: string, start = 100): string {
  const n = (state.counters.get(prefix) ?? start) + 1;
  state.counters.set(prefix, n);
  return `${prefix}-${n}`;
}

export function iso(state: MockState, minutesAgo: number): string {
  return new Date(state.now.getTime() - minutesAgo * 60000).toISOString();
}
