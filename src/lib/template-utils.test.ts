import { describe, expect, it } from "vitest";
import { formatDebtAmount, renderPaymentTemplate } from "./template-utils";

describe("renderPaymentTemplate", () => {
  it("substitutes all three variables", () => {
    const got = renderPaymentTemplate(
      "Здравствуйте, {имя}! Неоплачено занятий: {занятия}, сумма: {сумма}.",
      "Иван",
      "90 BYN",
      3,
    );
    expect(got).toBe("Здравствуйте, Иван! Неоплачено занятий: 3, сумма: 90 BYN.");
  });

  it("replaces repeated variables and leaves unknown text intact", () => {
    const got = renderPaymentTemplate("{имя} и ещё раз {имя}", "Мария", "0", 0);
    expect(got).toBe("Мария и ещё раз Мария");
  });
});

describe("formatDebtAmount", () => {
  it("single currency", () => {
    expect(formatDebtAmount({ BYN: 90 })).toBe("90 BYN");
  });

  it("multiple currencies join with plus, zero entries dropped", () => {
    expect(formatDebtAmount({ BYN: 90, USD: 50, EUR: 0 })).toBe("90 BYN + 50 USD");
  });
});
