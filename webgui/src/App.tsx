import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { Config, Device, Status } from "./types";
import StatusBar from "./components/StatusBar";
import PairList from "./components/PairList";
import KeyboardLayout from "./components/KeyboardLayout";

export default function App() {
    const [status, setStatus] = useState<Status | null>(null);
    const [devices, setDevices] = useState<Device[]>([]);
    const [config, setConfig] = useState<Config | null>(null);
    const [initialError, setInitialError] = useState<string | null>(null);
    const [actionError, setActionError] = useState<string | null>(null);
    const [statusBusy, setStatusBusy] = useState(false);
    const saveQueue = useRef<Promise<void>>(Promise.resolve());

    useEffect(() => {
        Promise.all([api.status(), api.devices(), api.getConfig()])
            .then(([s, d, c]) => {
                setStatus(s);
                setDevices(d);
                setConfig(c);
            })
            .catch((e) => setInitialError(String(e)));
    }, []);

    // poll status every 2s
    useEffect(() => {
        const id = setInterval(
            () =>
                api
                    .status()
                    .then(setStatus)
                    .catch(() => {}),
            2000,
        );
        return () => clearInterval(id);
    }, []);

    // Refresh devices so hot-plugged keyboards appear without a page reload.
    useEffect(() => {
        const id = setInterval(() => {
            api.devices().then(setDevices).catch(() => {});
        }, 5000);
        return () => clearInterval(id);
    }, []);

    function saveConfig(next: Config) {
        setConfig(next);
        setActionError(null);
        saveQueue.current = saveQueue.current
            .catch(() => {})
            .then(() => api.setConfig(next))
            .catch(async (error) => {
                setActionError(String(error));
                try {
                    setConfig(await api.getConfig());
                } catch {
                    // Preserve the useful write error if recovery also fails.
                }
            });
    }

    async function changeStatus(action: () => Promise<void>) {
        setStatusBusy(true);
        setActionError(null);
        try {
            await action();
            setStatus(await api.status());
        } catch (error) {
            setActionError(String(error));
        } finally {
            setStatusBusy(false);
        }
    }

    if (initialError) return <div className="error">{initialError}</div>;
    if (!config) return <div className="loading">loading...</div>;

    return (
        <div className="app">
            <header>
                <h1>snaptap</h1>
                <StatusBar
                    status={status}
                    busy={statusBusy}
                    onStart={() => changeStatus(api.start)}
                    onStop={() => changeStatus(api.stop)}
                />
            </header>
            {actionError && <div className="error">{actionError}</div>}
            <main>
                <KeyboardLayout
                    devices={devices}
                    config={config}
                    onConfigChange={saveConfig}
                />
                <PairList config={config} onConfigChange={saveConfig} />
            </main>
        </div>
    );
}
