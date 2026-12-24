/** The Drift app's own requests to its local proxy; the PCs themselves are reached only through it. */

import type { Connector, NearbyComputer, WaitingComputer } from "../state/computers";

async function call<T>(method: "GET" | "POST", path: string, body?: unknown): Promise<T> {
    const response = await fetch(`/app/api${path}`, {
        method,
        credentials: "same-origin",
        headers: body === undefined ? undefined : { "content-type": "application/json" },
        body: body === undefined ? undefined : JSON.stringify(body),
    });
    const value = (await response.json().catch(() => null)) as (T & { error?: string }) | null;
    if (!response.ok || !value) throw new Error(value?.error || `request failed (${response.status})`);

    return value;
}

/** Finding computers and asking one to connect, through the proxy. */
export const appConnector: Connector = {
    nearby: () => call<{ nearby: NearbyComputer[] }>("GET", "/nearby").then((value) => value.nearby),
    ask: (address) => call<WaitingComputer>("POST", "/ask", { address }),
    answer: (id) => call<{ id: string }>("POST", "/answer", { id }),
    cancel: (id) => call("POST", "/cancel", { id }),
};
