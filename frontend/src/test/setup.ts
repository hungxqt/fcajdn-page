import '@testing-library/jest-dom/vitest';
import { configure } from '@testing-library/react';

// Routes are code-split with React.lazy (Phase 7). The first dynamic import of a
// route chunk in jsdom can take longer than Testing Library's 1s default, so
// findBy*/waitFor get more time. Assertions are unchanged.
configure({ asyncUtilTimeout: 5000 });
