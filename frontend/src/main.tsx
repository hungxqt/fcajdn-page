import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { createBrowserRouter, RouterProvider } from 'react-router-dom';
import '@fontsource/geist/400.css';
import '@fontsource/geist/500.css';
import '@fontsource/geist/600.css';
import '@fontsource/geist/700.css';
import '@fontsource/geist-mono/400.css';
import '@fontsource/geist-mono/500.css';
import '@fontsource/geist-mono/600.css';
import './styles/tokens.css';
import './styles/themes.generated.css';
import './styles/tailwind.css';
import './styles/theme-transition.css';
import './styles/global.css';
import './styles/feedback.css';
import './styles/wave5.css';
import './styles/lucky-draw.css';
import './styles/lab-checklist.css';
import './styles/prep-checklist.css';
import './styles/directory.css';
import './styles/polls.css';
import './styles/members.css';
import './styles/badge-print.css';
import './styles/analytics.css';
import { registerWave5WebComponents } from './web-components';
import { appRoutes } from './routes';

registerWave5WebComponents();

const router = createBrowserRouter(appRoutes);

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <RouterProvider router={router} />
  </StrictMode>,
);
