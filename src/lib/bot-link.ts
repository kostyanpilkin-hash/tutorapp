import type { TgChatEntry } from "@/lib/api";

// Семейная привязка: чат ученика или родителя по карточке ученика.
export function familyChat(chats: TgChatEntry[] | undefined, studentId: string, role: string): TgChatEntry | null {
  return chats?.find((c) => c.role === role && c.student_id === studentId) ?? null;
}

// Текст приглашения с диплинком: если username бота известен —
// t.me/<name>?start=<code>, иначе голый код для ручного ввода.
export function inviteText(template: string, code: string, botUsername: string | null | undefined): string {
  const link = botUsername ? `https://t.me/${botUsername}?start=${code}` : code;
  return template.replace("{{link}}", link);
}
