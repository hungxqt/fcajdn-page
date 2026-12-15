import { useRoutes } from 'react-router-dom';
import { AuthProvider } from './context/AuthContext';
import { RealtimeProvider } from './context/RealtimeContext';
import { AppShell } from './components/layout/AppShell';
import { Toaster } from './components/ui/shadcn/sonner';
import { TooltipProvider } from './components/ui/shadcn/tooltip';
import { pageRoutes } from './routes';

export function AppRoutes() {
  const routes = useRoutes(pageRoutes);
  return <AppShell>{routes}</AppShell>;
}

export default function App() {
  return (
    <TooltipProvider>
      <AuthProvider>
        <RealtimeProvider>
          <AppRoutes />
          <Toaster position="bottom-right" />
        </RealtimeProvider>
      </AuthProvider>
    </TooltipProvider>
  );
}
