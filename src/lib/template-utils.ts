/**
 * Подстановки шаблонов напоминаний об оплате — зеркало backend render_template.
 * Используется для живого предпросмотра во вкладке «Шаблоны».
 */
export function renderPaymentTemplate(template: string, name: string, amount: string, count: number): string {
  return template
    .split("{имя}").join(name)
    .split("{сумма}").join(amount)
    .split("{занятия}").join(String(count));
}

/** Формат суммы долга для подстановки: одна валюта или перечисление через «+». */
export function formatDebtAmount(byCurrency: Record<string, number>): string {
  return Object.entries(byCurrency)
    .filter(([, v]) => v > 0)
    .map(([cur, v]) => `${v} ${cur}`)
    .join(" + ");
}
