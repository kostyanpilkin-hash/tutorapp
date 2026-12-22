import { describe, expect, it } from "vitest";
import { isOverdue, sortActive, splitHomework, defaultDecision, wrapUpHwState } from "./homework-utils";
import type { Homework } from "@/types/generated";

function hw(partial: Partial<Homework>): Homework {
  return {
    id: "h1",
    studentId: "s1",
    text: "задание",
    assignedAt: "2026-01-10T10:00:00Z",
    dueAt: null,
    status: "active",
    result: null,
    checkedAt: null,
    lessonKey: null,
    deliveredAt: null,
    doneAt: null,
    createdAt: "2026-01-10T10:00:00Z",
    updatedAt: "2026-01-10T10:00:00Z",
    ...partial,
  };
}

describe("isOverdue", () => {
  it("active homework with past due date is overdue", () => {
    expect(isOverdue(hw({ dueAt: "2026-01-10" }), "2026-01-11")).toBe(true);
  });
  it("due today is not overdue", () => {
    expect(isOverdue(hw({ dueAt: "2026-01-11" }), "2026-01-11")).toBe(false);
  });
  it("undated homework is never overdue", () => {
    expect(isOverdue(hw({ dueAt: null }), "2026-01-11")).toBe(false);
  });
  it("closed homework is never overdue", () => {
    expect(isOverdue(hw({ status: "closed", dueAt: "2026-01-01" }), "2026-01-11")).toBe(false);
  });
  it("homework created already overdue stays overdue (spec: legal input)", () => {
    expect(isOverdue(hw({ dueAt: "2020-01-01" }), "2026-01-11")).toBe(true);
  });
});

describe("sortActive", () => {
  it("dated first ascending, undated last", () => {
    const list = [
      hw({ id: "nodate", dueAt: null }),
      hw({ id: "late", dueAt: "2026-02-01" }),
      hw({ id: "early", dueAt: "2026-01-15" }),
    ];
    const sorted = sortActive(list);
    expect(sorted.map((h) => h.id)).toEqual(["early", "late", "nodate"]);
  });
});

describe("splitHomework", () => {
  it("splits and orders both groups", () => {
    const list = [
      hw({ id: "a1", status: "active", dueAt: "2026-01-20" }),
      hw({ id: "c1", status: "closed", checkedAt: "2026-01-05T10:00:00Z" }),
      hw({ id: "c2", status: "closed", checkedAt: "2026-01-08T10:00:00Z" }),
    ];
    const { active, closed } = splitHomework(list);
    expect(active.map((h) => h.id)).toEqual(["a1"]);
    expect(closed.map((h) => h.id)).toEqual(["c2", "c1"]);
  });
});

describe("defaultDecision", () => {
  it("done defaults to close, others to carry", () => {
    expect(defaultDecision("done")).toBe("close");
    expect(defaultDecision("partial")).toBe("carry");
    expect(defaultDecision("with_errors")).toBe("carry");
    expect(defaultDecision("not_done")).toBe("carry");
  });
});

describe("wrapUpHwState", () => {
  it("ask when nothing assigned, assigned otherwise", () => {
    expect(wrapUpHwState(false)).toBe("ask");
    expect(wrapUpHwState(true)).toBe("assigned");
  });
});
