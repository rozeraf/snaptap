import type { Config } from "../types";
import { pairColor } from "../pairColors";

interface Props {
    config: Config;
    onConfigChange: (c: Config) => void;
}

export default function PairList({ config, onConfigChange }: Props) {
    function remove(index: number) {
        onConfigChange({
            ...config,
            pairs: config.pairs.filter((_, i) => i !== index),
        });
    }

    return (
        <div className="pair-list">
            <h2>pairs</h2>
            {config.pairs.length === 0 && (
                <div className="pair-list-empty">no pairs configured</div>
            )}
            {config.pairs.map((pair, i) => {
                const c = pairColor(i, config.pairs.length);
                return (
                    <div key={i} className="pair">
                        <span className="pair-label" style={{ color: c }}>
                            {pair.label ?? `pair ${i + 1}`}
                        </span>
                        <span className="pair-keys">
                            <span
                                className="pair-key"
                                style={{ borderColor: c, color: c }}
                            >
                                {pair.a}
                            </span>
                            <span className="pair-sep">↔</span>
                            <span
                                className="pair-key"
                                style={{ borderColor: c, color: c }}
                            >
                                {pair.b}
                            </span>
                        </span>
                        <button
                            className="pair-remove"
                            disabled={config.pairs.length === 1}
                            title={config.pairs.length === 1 ? "at least one pair is required" : undefined}
                            onClick={() => remove(i)}
                        >
                            remove
                        </button>
                    </div>
                );
            })}
        </div>
    );
}
