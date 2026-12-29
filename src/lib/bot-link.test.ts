import { describe, it, expect } from "vitest";
import { familyChat, inviteText } from "./bot-link";
import type { TgChatEntry } from "./api";

const chat = (role: string, sid: string | null): TgChatEntry => ({
  chat_id: 1, role, student_id: sid, lang: "ru",
});

describe("familyChat", () => {
  const chats = [chat("student", "s1"), chat("parent", "s1"), chat("student", "s2"), chat("owner", null)];
  it("matches role + student", () => {
    expect(familyChat(chats, "s1", "parent")?.role).toBe("parent");
    expect(familyChat(chats, "s2", "student")?.student_id).toBe("s2");
  });
  it("misses other roles/students and undefined lists", () => {
    expect(familyChat(chats, "s1", "owner")).toBeNull();
    expect(familyChat(chats, "s9", "student")).toBeNull();
    expect(familyChat(undefined, "s1", "student")).toBeNull();
  });
});

describe("inviteText", () => {
  it("builds a deeplink when username is known", () => {
    expect(inviteText("go: {{link}}", "12345678", "MyBot")).toBe(
      "go: https://t.me/MyBot?start=12345678",
    );
  });
  it("falls back to the bare code without a username", () => {
    expect(inviteText("code: {{link}}", "12345678", null)).toBe("code: 12345678");
    expect(inviteText("code: {{link}}", "12345678", undefined)).toBe("code: 12345678");
  });
});
