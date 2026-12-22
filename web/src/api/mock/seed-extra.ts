// Advanced seed content: runs, services, schedules, a problem, workers, one module, backups.
import type { MockState } from './state.ts';

export function seedExtra(s: MockState): void {
  const at = (m: number): string => new Date(s.now.getTime() - m * 60000).toISOString();
  s.runs = [
    {
      id: 'RUN-SITE-27',
      project: 'my-site',
      pipeline: 'change',
      ticket: 'SITE-27',
      state: 'running',
      started_at: at(12),
      ended_at: null,
      steps: [
        { id: 'SITE-27-implement', run: 'RUN-SITE-27', ticket: 'SITE-27', name: 'implement', executor: 'agent', state: 'running', needs: [], attempts: ['SITE-27-A1'] },
        { id: 'SITE-27-verify', run: 'RUN-SITE-27', ticket: 'SITE-27', name: 'verify', executor: 'command', state: 'pending', needs: ['SITE-27-implement'], attempts: [] },
      ],
    },
    { id: 'RUN-SHOP-12', project: 'shop-api', pipeline: 'change', ticket: 'SHOP-12', state: 'succeeded', started_at: at(60), ended_at: at(9), steps: [] },
  ];
  s.services = [{ id: 'my-site-app', project: 'my-site', name: 'The site, running', enabled: true, route: '/apps/my-site/', port: 3000, status: { state: 'running', since: at(300) } }];
  s.schedules = [
    { id: 'docs-nightly', project: 'docs', name: 'Nightly link check', cron: '0 3 * * *', when: 'Every night at 3', enabled: true, overlap: 'skip', catch_up: 'one', last_run: { at: at(720), state: 'succeeded', run: 'RUN-SHOP-12' }, next_at: '2026-12-22T03:00:00.000Z' },
  ];
  s.incidents = [
    { id: 'INC-1', project: 'docs', ticket: 'DOCS-9', summary: 'The search index build failed three times.', cause: 'A setting the build needs is missing.', key: null, status: { state: 'open', opened_at: at(30) }, replayable: true },
  ];
  s.workers = [{ id: 'builtin', name: 'This computer', builtin: true, labels: ['linux', 'docker'], capacity: 8, used: 3, state: 'busy', last_seen: at(0) }];
  s.modules = [
    { id: 'example', name: 'Example module', version: '0.1.0', enabled: false, state: 'stopped', ui: [{ slot: 'nav', label: 'Example', element: 'example-page', entry: 'ui/example.js' }], permissions: ['tickets:read'] },
  ];
  s.backups = [
    { id: 'BK-9', at: at(360), size_bytes: 47_900_000, kind: 'automatic', verified: true },
    { id: 'BK-8', at: at(720), size_bytes: 47_100_000, kind: 'automatic', verified: true },
  ];
}
