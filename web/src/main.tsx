import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './app/App.tsx';
import { installMockForDev } from './api/mock/dev.ts';
import './fonts/index.ts';
import '../themes/base.css';
import './styles/global.css';
import './ui/ui.css';

async function start(): Promise<void> {
  await installMockForDev();
  const el = document.getElementById('root');
  if (el === null) throw new Error('the page has no #root');
  createRoot(el).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}

void start();
