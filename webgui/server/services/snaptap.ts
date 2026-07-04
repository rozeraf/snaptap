import type { Status } from "../../src/types";

// use systemctl so snaptap runs as root via the installed service
// this avoids permission issues with EVIOCGRAB

async function systemctl(
    ...args: string[]
): Promise<{ ok: boolean; out: string }> {
    const proc = Bun.spawn(["systemctl", ...args], {
        stdout: "pipe",
        stderr: "pipe",
    });
    await proc.exited;
    const out = await new Response(proc.stdout).text();
    return { ok: proc.exitCode === 0, out: out.trim() };
}

export async function getStatus(): Promise<Status> {
    const { ok, out } = await systemctl(
        "show",
        "snaptap",
        "--property=ActiveState,MainPID",
        "--value",
    );
    if (!ok) return { running: false };

    const lines = out.split("\n");
    const active = lines[0]?.trim();
    const pid = parseInt(lines[1]?.trim() ?? "0", 10);

    if (active === "active" && pid > 0) return { running: true, pid };
    return { running: false };
}

export async function start(): Promise<void> {
    await systemctl("start", "snaptap");
}

export async function stop(): Promise<void> {
    await systemctl("stop", "snaptap");
}

export async function reload(): Promise<void> {
    const { ok } = await systemctl("reload-or-restart", "snaptap");
    if (!ok) await start();
}
