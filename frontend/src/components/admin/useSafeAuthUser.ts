import * as AuthContextModule from '../../context/AuthContext';
import type { UserView } from '../../types/api';

const hasOptionalAuth = Object.prototype.hasOwnProperty.call(
  AuthContextModule,
  'useOptionalAuth',
);

const readAuth = hasOptionalAuth
  ? AuthContextModule.useOptionalAuth
  : AuthContextModule.useAuth;

export function useSafeAuthUser(): UserView | null {
  return readAuth()?.user ?? null;
}
