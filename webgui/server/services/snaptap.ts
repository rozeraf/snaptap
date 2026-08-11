import type { Status } from "../../src/types";

// use systemctl so snaptap runs as root via the installed service
// this avoids permission issues with EVIOCGRAB

async function systemctl(
    ...args: string[]
): Promise<{ ok: boolean; out: string; err: string }> {
    const proc = Bun.spawn(["systemctl", ...args], {
        stdout: "pipe",
        stderr: "pipe",
    });
    await proc.exited;
    const [out, err] = await Promise.all([
        new Response(proc.stdout).text(),
        new Response(proc.stderr).text(),
    ]);
    return { ok: proc.exitCode === 0, out: out.trim(), err: err.trim() };
}

async function systemctlOrThrow(...args: string[]): Promise<string> {
    const result = await systemctl(...args);
    if (!result.ok) {
        throw new Error(result.err || `systemctl ${args[0]} failed`);
    }
    return result.out;
}

export async function getStatus(): Promise<Status> {
    const { ok, out } = await systemctl(
        "show",
        "snaptap",
        "--property=ActiveState",
        "--property=MainPID",
    );
    if (!ok) return { running: false };

    const properties = new Map(
        out.split("\n").map((line) => {
            const separator = line.indexOf("=");
            return separator < 0
                ? [line, ""]
                : [line.slice(0, separator), line.slice(separator + 1)];
        }),
    );
    const active = properties.get("ActiveState");
    const pid = Number.parseInt(properties.get("MainPID") ?? "0", 10);

    if (active === "active" && pid > 0) return { running: true, pid };
    return { running: false };
}

export async function start(): Promise<void> {
    await systemctlOrThrow("start", "snaptap");
}

export async function stop(): Promise<void> {
    await systemctlOrThrow("stop", "snaptap");
}

export async function reload(): Promise<void> {
    await systemctlOrThrow("reload-or-restart", "snaptap");
}
