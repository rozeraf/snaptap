import type { Config } from "../../src/types";

const CONFIG_PATH = process.env.SNAPTAP_CONFIG ?? "/etc/snaptap/config.json";

const DEFAULT_CONFIG: Config = {
    pairs: [
        { a: "KEY_A", b: "KEY_D", label: "Strafe" },
        { a: "KEY_W", b: "KEY_S", label: "Move" },
        { a: "KEY_LEFT", b: "KEY_RIGHT", label: "Arrow H" },
        { a: "KEY_UP", b: "KEY_DOWN", label: "Arrow V" },
    ],
};

export async function readConfig(): Promise<Config> {
    try {
        const text = await Bun.file(CONFIG_PATH).text();
        return JSON.parse(text) as Config;
    } catch {
        return DEFAULT_CONFIG;
    }
}

export async function writeConfig(config: Config): Promise<void> {
    const json = JSON.stringify(config, null, 2);

    await Bun.spawn(
        [
            "sudo",
            "mkdir",
            "-p",
            CONFIG_PATH.slice(0, CONFIG_PATH.lastIndexOf("/")),
        ],
        { stdout: "ignore", stderr: "ignore" },
    ).exited;

    // write via tee with sudo so we can write to /etc/snaptap/ without running
    // the whole webgui server as root
    const proc = Bun.spawn(["sudo", "tee", CONFIG_PATH], {
        stdin: "pipe",
        stdout: "ignore",
        stderr: "pipe",
    });
    proc.stdin.write(json);
    proc.stdin.end();
    await proc.exited;

    if (proc.exitCode !== 0) {
        const err = await new Response(proc.stderr).text();
        throw new Error(`writeConfig failed: ${err}`);
    }
}
