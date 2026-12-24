import { describe, expect, it } from "vitest";
import { deleteVsRowLines, diffSides, formatValue, parseSide } from "@/lib/overwrites";

describe("parseSide", () => {
  it("разбирает снимок строки", () => {
    const s = parseSide('{"id":"s1","name":"Иван","version":3}');
    expect(s.kind).toBe("row");
    if (s.kind === "row") expect(s.fields.name).toBe("Иван");
  });

  it("разбирает метку удаления", () => {
    const s = parseSide('{"op":"delete","version":5}');
    expect(s).toEqual({ kind: "delete", version: 5 });
  });

  it("не падает на битом json", () => {
    expect(parseSide("не json").kind).toBe("unknown");
    expect(parseSide("null").kind).toBe("unknown");
  });
});

describe("diffSides", () => {
  const loser = parseSide('{"id":"s1","name":"Проигравший","phone":null,"version":2}');
  const winner = parseSide('{"id":"s1","name":"Победитель","phone":null,"version":3}');

  it("подсвечивает только различающиеся поля", () => {
    const lines = diffSides(loser, winner);
    const byField = Object.fromEntries(lines.map((l) => [l.field, l]));
    expect(byField.name.differs).toBe(true);
    expect(byField.id.differs).toBe(false);
    expect(byField.phone.differs).toBe(false);
  });

  it("колонка версии не участвует — она известна из механики", () => {
    const lines = diffSides(loser, winner);
    expect(lines.find((l) => l.field === "version")).toBeUndefined();
  });

  it("метка удаления не даёт таблицы полей", () => {
    expect(diffSides(parseSide('{"op":"delete","version":2}'), winner)).toEqual([]);
  });
});

describe("formatValue", () => {
  it("null прочерк, boolean словом", () => {
    expect(formatValue(null)).toBe("—");
    expect(formatValue(true)).toBe("да");
    expect(formatValue(42)).toBe("42");
  });
});

describe("deleteVsRowLines", () => {
  const row = parseSide('{"id":"s1","name":"Мария","version":3}');
  const del = parseSide('{"op":"delete","version":5}');

  it("строка-проигравшая: значения в колонке проигравшей, прочерки у победителя", () => {
    const lines = deleteVsRowLines(row, del);
    const byField = Object.fromEntries(lines.map((l) => [l.field, l]));
    expect(byField.name.loser).toBe("Мария");
    expect(byField.name.winner).toBe("—");
    expect(lines.find((l) => l.field === "version")).toBeUndefined();
  });

  it("строка-победитель: зеркально", () => {
    const lines = deleteVsRowLines(del, row);
    const byField = Object.fromEntries(lines.map((l) => [l.field, l]));
    expect(byField.name.winner).toBe("Мария");
    expect(byField.name.loser).toBe("—");
  });

  it("две строки или два удаления — не наш случай", () => {
    expect(deleteVsRowLines(row, row)).toEqual([]);
    expect(deleteVsRowLines(del, del)).toEqual([]);
  });
});
