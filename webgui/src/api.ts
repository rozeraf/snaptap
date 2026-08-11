import type { Config, Device, Status } from "./types";

const base = "/api";

async function json<T>(res: Response): Promise<T> {
    if (!res.ok) throw await responseError(res);
    return res.json() as Promise<T>;
}

async function responseError(res: Response): Promise<Error> {
    try {
        const body = (await res.json()) as { error?: unknown };
        if (typeof body.error === "string") return new Error(body.error);
    } catch {
        // The response is not JSON; fall back to its HTTP status.
    }
    return new Error(`${res.status} ${res.statusText}`);
}

async function empty(res: Response): Promise<void> {
    if (!res.ok) throw await responseError(res);
}

export const api = {
    status: (): Promise<Status> => fetch(`${base}/status`).then(json<Status>),
    start: (): Promise<void> =>
        fetch(`${base}/start`, { method: "POST" }).then(empty),
    stop: (): Promise<void> =>
        fetch(`${base}/stop`, { method: "POST" }).then(empty),
    devices: (): Promise<Device[]> =>
        fetch(`${base}/devices`).then(json<Device[]>),
    getConfig: (): Promise<Config> =>
        fetch(`${base}/config`).then(json<Config>),
    setConfig: (config: Config): Promise<void> =>
        fetch(`${base}/config`, {
            method: "PUT",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify(config),
        }).then(empty),
};
