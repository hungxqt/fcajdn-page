import { expect, type APIRequestContext } from '@playwright/test';
import { BASE_URL, apiLogin, apiRegisterAndVerify, uniqueEmail, type ApiSession } from './helpers';

export async function createApplicant(request: APIRequestContext, prefix: string, name: string) {
  const account = await apiRegisterAndVerify(request, { email: uniqueEmail(prefix), name });
  const session = await apiLogin(request, account.email, account.password);
  return { ...account, session };
}

export async function applyForEvent(
  request: APIRequestContext,
  session: ApiSession,
  eventId: string,
  reason: string,
): Promise<{ id: string }> {
  const response = await request.post(`${BASE_URL}/api/v1/events/${eventId}/registrations`, {
    headers: session.headers,
    data: { reason },
  });
  expect(response.status(), 'Apply for fixture event').toBe(201);
  return response.json();
}
