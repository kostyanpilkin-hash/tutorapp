import { describe, expect, it } from "vitest";
import { lessonIdentity, reviewIsEmpty } from "./review-utils";

describe("lessonIdentity", () => {
  it("series instance: row id before ::, date from instant", () => {
    const { lessonRowId, lessonDate } = lessonIdentity({
      id: "abc-123::2026-01-15T17:00:00.000Z",
      startAt: "2026-01-15T17:00:00.000Z",
    });
    expect(lessonRowId).toBe("abc-123");
    // local date of the instant — the test runner's timezone applies;
    // 17:00 UTC is the same calendar day almost everywhere except extreme east.
    expect(lessonDate).toMatch(/^2026-01-1[56]$/);
  });

  it("single lesson: whole id is the row id", () => {
    const { lessonRowId } = lessonIdentity({ id: "plain-row", startAt: "2026-01-15T17:00:00.000Z" });
    expect(lessonRowId).toBe("plain-row");
  });

  it("date matches the calendar pattern the calendar itself uses", () => {
    const d = new Date("2026-01-15T17:00:00.000Z");
    const expected = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    expect(lessonIdentity({ id: "x", startAt: "2026-01-15T17:00:00.000Z" }).lessonDate).toBe(expected);
  });
});

describe("reviewIsEmpty", () => {
  it("empty when everything is null/blank", () => {
    expect(reviewIsEmpty(null, null, null)).toBe(true);
    expect(reviewIsEmpty(null, "", "   ")).toBe(true);
  });

  it("non-empty with any single field", () => {
    expect(reviewIsEmpty("fire", null, null)).toBe(false);
    expect(reviewIsEmpty(null, "работал активно", null)).toBe(false);
    expect(reviewIsEmpty(null, null, "текст")).toBe(false);
  });
});
