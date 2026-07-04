import type { Config, Device, Status } from "./types";

const base = "/api";

async function json<T>(res: Response): Promise<T> {
    if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
    return res.json() as Promise<T>;
}

export const api = {
    status: (): Promise<Status> => fetch(`${base}/status`).then(json<Status>),
    start: (): Promise<void> =>
        fetch(`${base}/start`, { method: "POST" }).then(() => {}),
    stop: (): Promise<void> =>
        fetch(`${base}/stop`, { method: "POST" }).then(() => {}),
    devices: (): Promise<Device[]> =>
        fetch(`${base}/devices`).then(json<Device[]>),
    getConfig: (): Promise<Config> =>
        fetch(`${base}/config`).then(json<Config>),
    setConfig: (config: Config): Promise<void> =>
        fetch(`${base}/config`, {
            method: "PUT",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify(config),
        }).then(() => {}),
};

// websocket for live key picking
// server streams KeyEvent JSON over /ws
export function openKeyStream(
    onEvent: (e: import("./types").KeyEvent) => void,
): () => void {
    const ws = new WebSocket(`ws://${location.host}/ws`);
    ws.onmessage = (msg) => {
        try {
            onEvent(JSON.parse(msg.data));
        } catch {
            /* malformed message */
        }
    };
    return () => ws.close();
}
