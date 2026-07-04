import { useEffect, useState } from "react";
import { api } from "./api";
import type { Config, Device, Status } from "./types";
import StatusBar from "./components/StatusBar";
import PairList from "./components/PairList";
import KeyboardLayout from "./components/KeyboardLayout";

export default function App() {
    const [status, setStatus] = useState<Status | null>(null);
    const [devices, setDevices] = useState<Device[]>([]);
    const [config, setConfig] = useState<Config | null>(null);
    const [error, setError] = useState<string | null>(null);

    useEffect(() => {
        Promise.all([api.status(), api.devices(), api.getConfig()])
            .then(([s, d, c]) => {
                setStatus(s);
                setDevices(d);
                setConfig(c);
            })
            .catch((e) => setError(String(e)));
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

    async function saveConfig(next: Config) {
        setConfig(next);
        await api.setConfig(next);
    }

    if (error) return <div className="error">{error}</div>;
    if (!config) return <div className="loading">loading...</div>;

    return (
        <div className="app">
            <header>
                <h1>snaptap</h1>
                <StatusBar
                    status={status}
                    onStart={() =>
                        api.start().then(() => api.status().then(setStatus))
                    }
                    onStop={() =>
                        api.stop().then(() => api.status().then(setStatus))
                    }
                />
            </header>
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
