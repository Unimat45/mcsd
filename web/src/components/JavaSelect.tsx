import { useQuery } from "@tanstack/react-query";

import { javaQuery } from "~/api/queries";

const COMMON = [8, 11, 17, 21, 25];

interface Props {
    id?: string;
    /** "" = automatic. */
    value: string;
    onChange: (value: string) => void;
    /** Java version the Minecraft version needs; anything older cannot run it. */
    required: number | null;
    disabled?: boolean;
}

/** Pick the Java version a server runs on: automatic, or one specific version. */
export function JavaSelect({ id, value, onChange, required, disabled }: Props) {
    const installed = new Set(useQuery(javaQuery()).data?.map((r) => r.major));
    const options = [...new Set([...COMMON, ...installed, ...(value ? [Number(value)] : [])])].sort((a, b) => b - a);

    return (
        <select id={id} className="input" value={value} onChange={(e) => onChange(e.target.value)} disabled={disabled}>
            <option value="">Automatic{required ? ` (Java ${required}+)` : ""}</option>
            {options.map((m) => (
                <option key={m} value={m} disabled={required !== null && m < required && String(m) !== value}>
                    Java {m}
                    {installed.has(m) ? " (installed)" : " (downloaded on start)"}
                </option>
            ))}
        </select>
    );
}
