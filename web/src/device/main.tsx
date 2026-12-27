import './app.css';
import { createRoot } from 'react-dom/client';
import { startPolling } from './state/device';
import { App } from './ui/App';

// The build replaces the mode, so a production bundle drops this branch.
if (import.meta.env.MODE === 'mock') {
  const { startDeviceMock } = await import('./mocks/browser');
  await startDeviceMock();
}

void startPolling();

const root = document.getElementById('app');
if (root) createRoot(root).render(<App />);
