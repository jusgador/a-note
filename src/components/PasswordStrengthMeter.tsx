import React, { useMemo } from "react";
import { useI18n } from "../i18n";
import { estimatePasswordStrength } from "../passwordStrength";

const BAR_COLORS = ["bg-rose-500", "bg-orange-500", "bg-amber-500", "bg-emerald-600"];
const TEXT_COLORS = ["text-rose-700", "text-orange-700", "text-amber-700", "text-emerald-700"];

/**
 * Shows how hard the password being typed is to guess. Informative only: it never prevents
 * the password from being used.
 */
export const PasswordStrengthMeter: React.FC<{ password: string }> = ({ password }) => {
  const { t } = useI18n();
  const { bits, level } = useMemo(() => estimatePasswordStrength(password), [password]);
  if (!password) return null;

  const label = [
    t("Muito fraca", "Very weak"),
    t("Fraca", "Weak"),
    t("Razoável", "Reasonable"),
    t("Forte", "Strong"),
  ][level];
  const hint = [
    t(
      "Quem copiar o arquivo do cofre descobre esta senha em pouco tempo. Use uma frase de 5 ou mais palavras ao acaso.",
      "Anyone who copies the vault file finds this password quickly. Use a phrase of 5 or more random words."
    ),
    t(
      "Resiste a curiosos, não a um ataque dedicado ao arquivo do cofre. Mais palavras ou caracteres ajudam mais do que símbolos.",
      "Holds against the curious, not against a dedicated attack on the vault file. More words or characters help more than symbols."
    ),
    t(
      "Boa para o dia a dia. Mais uma ou duas palavras a deixam forte.",
      "Good for everyday use. One or two more words make it strong."
    ),
    t(
      "Difícil de adivinhar mesmo com o arquivo do cofre em mãos.",
      "Hard to guess even with the vault file in hand."
    ),
  ][level];

  return (
    <div className="mt-1.5" data-password-strength={level}>
      <div
        className="flex gap-1"
        role="meter"
        aria-valuemin={0}
        aria-valuemax={3}
        aria-valuenow={level}
        aria-valuetext={label}
        aria-label={t("Força da senha", "Password strength")}
      >
        {[0, 1, 2, 3].map((i) => (
          <span
            key={i}
            className={`h-1 flex-1 rounded-full ${i <= level ? BAR_COLORS[level] : "bg-[#e7e0d4]"}`}
          />
        ))}
      </div>
      <p className="mt-1 text-[11px] leading-snug text-[#57534e]">
        <span className={`font-semibold ${TEXT_COLORS[level]}`}>{label}</span>
        <span className="opacity-70">
          {" "}
          ({t(`estimativa: ~${bits} bits`, `estimate: ~${bits} bits`)})
        </span>
        {" — "}
        {hint}
      </p>
    </div>
  );
};
