// A development page for looking at setup in a browser: the real pages against the mock of the setup server.
// Not part of the build. Serve the web folder with Vite and open /setup-preview.html#/setup/folders?engine=missing
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from '../../app/App.tsx';
import { installMockForDev } from '../../api/mock/dev.ts';
import '../../fonts/index.ts';
import '../../../themes/base.css';
import '../../styles/global.css';
import '../../ui/ui.css';
import { WizardProvider } from './context.tsx';
import { routes } from './index.tsx';
import { createMockWizard } from './mock-server.ts';
import type { Knobs } from './mock-server.ts';

async function start(): Promise<void> {
  await installMockForDev();
  const query = new URLSearchParams(window.location.search);
  const engine = query.get('engine');
  const knobs: Partial<Knobs> = {};
  if (engine === 'running' || engine === 'stopped' || engine === 'missing' || engine === 'restart') knobs.engine = engine;
  if (query.get('elevation') === 'refused') knobs.elevation = 'refused';
  const wizard = createMockWizard({ ...knobs, ticks: 8 });
  const el = document.getElementById('root');
  if (el === null) throw new Error('the page has no #root');
  createRoot(el).render(
    <StrictMode>
      <WizardProvider client={wizard.client} pollMs={500}>
        <App routes={routes} stream={false} />
      </WizardProvider>
    </StrictMode>,
  );
}

void start();
