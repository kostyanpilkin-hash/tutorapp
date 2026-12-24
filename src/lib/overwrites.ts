// Разбор и сравнение сторон перезаписи для экрана синхронизации.
// loser_json/winner_json — либо полный снимок строки, либо метка удаления
// {"op":"delete","version":N} — так пишет журнал применения.

export type OverwriteSide =
  | { kind: "row"; fields: Record<string, unknown> }
  | { kind: "delete"; version: number }
  | { kind: "unknown" };

export function parseSide(json: string): OverwriteSide {
  try {
    const v = JSON.parse(json) as Record<string, unknown>;
    if (v && typeof v === "object" && v.op === "delete") {
      return { kind: "delete", version: Number(v.version) || 0 };
    }
    if (v && typeof v === "object") {
      return { kind: "row", fields: v };
    }
    return { kind: "unknown" };
  } catch {
    return { kind: "unknown" };
  }
}

export interface DiffLine {
  field: string;
  loser: string;
  winner: string;
  differs: boolean;
}

export function formatValue(v: unknown): string {
  if (v === null || v === undefined) return "—";
  if (typeof v === "boolean") return v ? "да" : "нет";
  if (typeof v === "object") return JSON.stringify(v);
  return String(v);
}

// Поля-аннотации версии и служебные метки в сравнении содержимого не интересны:
/// они и так известны из механики встречи.
const SKIP_FIELDS = new Set(["version"]);

export function diffSides(loser: OverwriteSide, winner: OverwriteSide): DiffLine[] {
  if (loser.kind !== "row" || winner.kind !== "row") return [];
  const keys = [...new Set([...Object.keys(loser.fields), ...Object.keys(winner.fields)])]
    .filter((k) => !SKIP_FIELDS.has(k))
    .sort();
  return keys.map((field) => {
    const l = formatValue(loser.fields[field]);
    const w = formatValue(winner.fields[field]);
    return { field, loser: l, winner: w, differs: l !== w };
  });
}

// Односторонний случай «удаление против строки»: попарного diff полей нет,
/// но показать содержимое строки всё равно нужно — на месте удаления прочерки.
export function deleteVsRowLines(loser: OverwriteSide, winner: OverwriteSide): DiffLine[] {
  const rowSide = loser.kind === "row" ? loser : winner.kind === "row" ? winner : null;
  if (!rowSide || rowSide.kind !== "row") return [];
  if (loser.kind === "row" && winner.kind === "row") return [];
  const rowIsLoser = loser.kind === "row";
  return Object.entries(rowSide.fields)
    .filter(([k]) => !SKIP_FIELDS.has(k))
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([field, v]) => ({
      field,
      loser: rowIsLoser ? formatValue(v) : "—",
      winner: rowIsLoser ? "—" : formatValue(v),
      differs: true,
    }));
}
