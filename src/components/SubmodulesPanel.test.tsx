// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, expect, it, vi } from "vitest";
import type * as Api from "@/lib/api";
import { addSubmodule, listSubmodules } from "@/lib/api";
import { useWorkspaceUiStore } from "@/stores/workspaceStore";
import { SubmodulesPanel } from "./SubmodulesPanel";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof Api>()),
  addSubmodule: vi.fn(),
  listSubmodules: vi.fn(),
}));

function mountEmptyRepo() {
  vi.mocked(listSubmodules).mockResolvedValue([]);
  useWorkspaceUiStore.setState({ activeWorkspaceId: "ws", activeRepoId: "repo", historyEpoch: 0 });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <SubmodulesPanel />
    </QueryClientProvider>,
  );
}

afterEach(cleanup);

it("lets an empty section collapse and open its add form from the header", async () => {
  mountEmptyRepo();
  const title = screen.getByRole("button", { name: "submodules.title" });
  const plus = screen.getByRole("button", { name: "submodules.add.button" });
  expect(title.getAttribute("aria-expanded")).toBe("true");
  expect(plus.textContent).toBe("");

  fireEvent.click(title);
  expect(title.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("button", { name: "submodules.add.button" })).toBe(plus);

  fireEvent.click(plus);
  const url = screen.getByPlaceholderText("submodules.add.urlPlaceholder");
  expect(title.getAttribute("aria-expanded")).toBe("true");
  await waitFor(() => expect(document.activeElement).toBe(url));
  fireEvent.change(url, { target: { value: "https://example.test/submodule" } });
  fireEvent.click(title);
  expect(screen.queryByPlaceholderText("submodules.add.urlPlaceholder")).toBeNull();

  fireEvent.click(plus);
  const reopened = screen.getByPlaceholderText("submodules.add.urlPlaceholder");
  expect(reopened).toHaveProperty("value", "https://example.test/submodule");
  await waitFor(() => expect(document.activeElement).toBe(reopened));

  fireEvent.click(screen.getByRole("button", { name: "common.cancel" }));
  expect(screen.queryByPlaceholderText("submodules.add.urlPlaceholder")).toBeNull();
  expect(addSubmodule).not.toHaveBeenCalled();
});

it("clears the add draft when the active repository changes", () => {
  mountEmptyRepo();
  const plus = screen.getByRole("button", { name: "submodules.add.button" });
  const urlPlaceholder = "submodules.add.urlPlaceholder";
  fireEvent.click(plus);
  fireEvent.change(screen.getByPlaceholderText(urlPlaceholder), {
    target: { value: "https://example.test/first-repo-only" },
  });
  act(() => useWorkspaceUiStore.setState({ activeRepoId: "other-repo" }));

  expect(screen.queryByPlaceholderText(urlPlaceholder)).toBeNull();
  fireEvent.click(plus);
  expect(screen.getByPlaceholderText(urlPlaceholder)).toHaveProperty("value", "");
});
