import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import type {
  UserRegistrationHistoryItemView,
  UserRegistrationHistoryResponse,
} from "../../types/api";
import { UserRegistrationHistoryCard } from "./UserRegistrationHistoryCard";

const USER_A = "67eed574-9680-43e2-8cb4-31b7c7421891";
const USER_B = "f572aad4-5763-4a9c-a7b7-54755a4209d8";
const EVENT = "798d8438-4f63-4eda-8754-81740d593e92";
const REGISTRATION = "355ece5c-33b0-42a4-a464-6333027c4775";

const latest: UserRegistrationHistoryItemView = {
  registration_id: REGISTRATION,
  status: "registered",
  applied_at: "2026-11-01T00:00:00Z",
  event: {
    id: EVENT,
    title: "Cloud Engineering Day",
    status: "completed",
    starts_at: "2026-12-20T02:00:00Z",
    ends_at: "2026-12-20T05:00:00Z",
  },
  reason: "Tôi muốn học thêm về AWS.",
  can_view_application: true,
};

function registrationUrl(userId = USER_A, page = 1) {
  return `/api/v1/admin/users/${userId}/registrations?page=${page}&page_size=20`;
}

function listResponse(data: UserRegistrationHistoryItemView[], page = 1, total = data.length) {
  const result: UserRegistrationHistoryResponse = {
    data,
    meta: { page, page_size: 20, total_items: total, total_pages: Math.ceil(total / 20) },
  };
  return Response.json(result);
}

function renderCard(userId = USER_A, registrationCount = 1) {
  return (
    <MemoryRouter>
      <UserRegistrationHistoryCard userId={userId} registrationCount={registrationCount} />
    </MemoryRouter>
  );
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("UserRegistrationHistoryCard", () => {
  it("renders stored reasons and separates event status, application attempts, and legacy records", async () => {
    const priorAttempt = {
      ...latest,
      registration_id: "57bb8df4-8007-49a1-aba5-fc59ca623ccc",
      status: "rejected",
      reason: "Học thực hành với nhóm.",
    } satisfies UserRegistrationHistoryItemView;
    const legacy = {
      ...latest,
      registration_id: "c7b2a37d-f36e-43bc-a150-617bacaeb973",
      status: "revoked",
      reason: null,
      can_view_application: false,
    } satisfies UserRegistrationHistoryItemView;
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) =>
      input === registrationUrl()
        ? listResponse([latest, priorAttempt, legacy])
        : Response.json({ error: "not_found" }, { status: 404 }),
    );
    render(renderCard());

    const table = await screen.findByRole("table");
    expect(within(table).getAllByRole("columnheader").map((cell) => cell.textContent)).toEqual([
      "Event", "Applied at", "Status", "Reason for attending", "Action",
    ]);
    const [, latestRow, priorRow, legacyRow] = within(table).getAllByRole("row");
    expect(within(latestRow).getByRole("link", { name: latest.event.title }))
      .toHaveAttribute("href", `/admin/events/${EVENT}`);
    expect(within(latestRow).getByText("Completed")).toBeInTheDocument();
    expect(within(latestRow).getByText("Approved")).toBeInTheDocument();
    expect(within(latestRow).getByText("11/01/2026, 07:00 AM"))
      .toHaveAttribute("datetime", latest.applied_at);
    expect(within(latestRow).getByText(latest.reason!)).toBeInTheDocument();
    expect(within(latestRow).getByRole("link", { name: "View application" }))
      .toHaveAttribute("href", `/admin/registrations/${REGISTRATION}`);
    expect(within(priorRow).getByText("Rejected")).toBeInTheDocument();
    expect(within(priorRow).getByRole("link", { name: "View application" }))
      .toHaveAttribute("href", `/admin/registrations/${priorAttempt.registration_id}`);
    expect(within(legacyRow).getByText("Revoked")).toBeInTheDocument();
    expect(within(legacyRow).getByText("No reason saved")).toBeInTheDocument();
    expect(within(legacyRow).queryByRole("link", { name: "View application" })).toBeNull();
    expect(fetchMock.mock.calls.map(([input]) => input)).toEqual([registrationUrl()]);
  });

  it("expands and collapses a long Unicode reason with line breaks and literal HTML", async () => {
    const reason = `Tiếng Việt ☁️\n<script>example</script>\n${"Đà Nẵng 🚀 ".repeat(30)}\nDòng cuối.`;
    vi.spyOn(globalThis, "fetch").mockResolvedValue(listResponse([{ ...latest, reason }]));
    const { container } = render(renderCard());

    const disclosure = await screen.findByRole("button", { name: "Show full reason" });
    expect(disclosure).toHaveAttribute("aria-expanded", "false");
    const controlled = document.getElementById(disclosure.getAttribute("aria-controls")!);
    expect(controlled?.textContent).toContain("Tiếng Việt ☁️\n<script>example</script>\n");
    expect(controlled?.textContent).not.toContain("Dòng cuối.");
    expect(controlled).toHaveClass("whitespace-pre-wrap", "wrap-anywhere");
    fireEvent.click(disclosure);
    expect(disclosure).toHaveAccessibleName("Show less");
    expect(disclosure).toHaveAttribute("aria-expanded", "true");
    expect(controlled?.textContent).toBe(reason);
    expect(container.querySelector("script")).toBeNull();
    fireEvent.click(disclosure);
    expect(disclosure).toHaveAttribute("aria-expanded", "false");
    expect(controlled?.textContent).not.toContain("Dòng cuối.");
  });

  it.each([375, 768, 1440])("uses the appropriate list layout at %i px", async (width) => {
    const media = vi.fn((query: string) => ({
      matches: width <= 1023,
      media: query,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    }));
    vi.stubGlobal("matchMedia", media);
    vi.spyOn(globalThis, "fetch").mockResolvedValue(listResponse([latest]));
    render(renderCard());

    expect(await screen.findByRole("link", { name: latest.event.title })).toBeInTheDocument();
    expect(media).toHaveBeenCalledWith("(max-width: 1023px)");
    if (width <= 1023) {
      const list = screen.getByRole("list", { name: "Registration records" });
      expect(within(list).getByText("Reason for attending")).toBeInTheDocument();
      expect(within(list).getByRole("link", { name: "View application" })).toBeInTheDocument();
      expect(screen.queryByRole("table")).toBeNull();
    } else {
      expect(screen.getByRole("table")).toBeInTheDocument();
      expect(screen.queryByRole("list", { name: "Registration records" })).toBeNull();
    }
  });

  it("announces loading and empty results separately", async () => {
    let resolve!: (response: Response) => void;
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(() =>
      new Promise<Response>((done) => { resolve = done; }),
    );
    render(renderCard());

    expect(screen.getByRole("status")).toHaveTextContent("Loading registration history");
    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    await act(async () => resolve(listResponse([])));
    expect(await screen.findByText("No registration history yet")).toBeInTheDocument();
    expect(screen.queryByRole("status")).toBeNull();
  });

  it.each([
    { status: 403, code: "forbidden" },
    { status: 404, code: "user_not_found" },
    { status: 500, code: "internal_server_error" },
  ])("shows a local retry action after HTTP $status", async ({ status, code }) => {
    let serverError = true;
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      if (input !== registrationUrl()) return Response.json({}, { status: 404 });
      if (serverError) return Response.json({ error: code }, { status });
      return listResponse([latest]);
    });
    render(renderCard());

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Could not load registration history");
    expect(screen.queryByText("No registration history yet")).toBeNull();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    serverError = false;
    fireEvent.click(within(alert).getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("link", { name: latest.event.title })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it("keeps page two on a refresh and returns to the last available page when the list shrinks", async () => {
    let total = 23;
    const secondPage = { ...latest, event: { ...latest.event, title: "Second page event" } };
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      if (input === registrationUrl(USER_A, 2)) {
        return listResponse(total > 20 ? [secondPage] : [], 2, total);
      }
      if (input === registrationUrl()) return listResponse([latest], 1, total);
      return Response.json({}, { status: 404 });
    });
    const { rerender } = render(renderCard(USER_A, total));
    await screen.findByRole("link", { name: latest.event.title });
    const [, bottomPagination] = screen.getAllByRole("navigation", { name: "Pagination" });
    fireEvent.click(within(bottomPagination).getByRole("button", { name: "Next" }));
    expect(await screen.findByRole("link", { name: secondPage.event.title })).toBeInTheDocument();
    expect(screen.getByRole("group", { name: "Top pagination, page 2 of 2" })).toHaveFocus();

    total = 22;
    rerender(renderCard(USER_A, total));
    await waitFor(() => expect(screen.getAllByText("Page 2 of 2 · 22 total items")).toHaveLength(2));

    total = 20;
    rerender(renderCard(USER_A, total));
    expect(await screen.findByRole("link", { name: latest.event.title })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "Pagination" })).toBeNull();
    expect(fetchMock.mock.calls.map(([input]) => input)).toEqual([
      registrationUrl(), registrationUrl(USER_A, 2), registrationUrl(USER_A, 2),
      registrationUrl(USER_A, 2), registrationUrl(),
    ]);
  });

  it("aborts an old user's request and starts the new user on page one", async () => {
    let resolveOld!: (response: Response) => void;
    let oldSignal: AbortSignal | null | undefined;
    const secondUser = { ...latest, event: { ...latest.event, title: "New user event" } };
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      if (input === registrationUrl()) return listResponse([latest], 1, 21);
      if (input === registrationUrl(USER_A, 2)) {
        oldSignal = init?.signal;
        return new Promise<Response>((done) => { resolveOld = done; });
      }
      if (input === registrationUrl(USER_B)) return listResponse([secondUser]);
      return Response.json({}, { status: 404 });
    });

    const { rerender } = render(renderCard());
    await screen.findByRole("link", { name: latest.event.title });
    const [topPagination] = screen.getAllByRole("navigation", { name: "Pagination" });
    fireEvent.click(within(topPagination).getByRole("button", { name: "Next" }));
    await waitFor(() => expect(oldSignal).toBeDefined());

    rerender(renderCard(USER_B));
    expect(screen.queryByText(latest.reason!)).toBeNull();
    expect(await screen.findByRole("link", { name: secondUser.event.title })).toBeInTheDocument();
    expect(oldSignal?.aborted).toBe(true);
    await act(async () => resolveOld(listResponse([{ ...latest, reason: "Old user reason" }], 2, 21)));
    expect(screen.queryByText("Old user reason")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(fetchMock.mock.calls.map(([input]) => input)).toEqual([
      registrationUrl(), registrationUrl(USER_A, 2), registrationUrl(USER_B),
    ]);
  });
});
