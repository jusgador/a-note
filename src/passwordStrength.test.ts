import { describe, expect, it } from "vitest";
import { estimatePasswordStrength } from "./passwordStrength";

const level = (password: string) => estimatePasswordStrength(password).level;
const bits = (password: string) => estimatePasswordStrength(password).bits;

describe("estimatePasswordStrength", () => {
  it("rates what the app still accepts but an offline attack breaks at once", () => {
    for (const weak of ["", "1234", "abcd", "senha", "Senha123", "qwertyuiop", "aaaaaaaaaaaa", "12345678"]) {
      expect(level(weak), weak).toBe(0);
    }
  });

  it("does not take a common password for strong because of its length or symbols", () => {
    expect(level("P@ssw0rd")).toBeLessThanOrEqual(1);
    expect(level("senha-123")).toBe(0);
  });

  it("counts a phrase by its words, not by its letters", () => {
    expect(bits("cavalo bateria grampo correto")).toBe(48);
    expect(level("cavalo bateria grampo correto")).toBe(1);
    expect(level("cavalo bateria grampo correto nuvem")).toBe(2);
    expect(level("cavalo-bateria-grampo-correto-nuvem-janela-pedra")).toBe(3);
    // Accents are letters too
    expect(bits("maçã pêssego")).toBe(24);
  });

  it("rates random characters by how many kinds and how many there are", () => {
    expect(level("k7Qp2xVm")).toBe(1);
    expect(level("k7Qp2xVm9Lw4")).toBe(2);
    expect(level("k7Qp2xVm9Lw4Zt6B")).toBe(3);
    expect(level("ANOTE-K7QP-2XVM-9LW4-ZT6B-H3RN-C8DJ")).toBe(3);
  });

  it("gives almost nothing for repeated or sequential characters", () => {
    // Eight more characters, worth about as much as two
    expect(bits("k7Qp2xVmaaaaaaaa")).toBeLessThan(bits("k7Qp2xVm") + 15);
    expect(bits("abcdefghijklmnop")).toBeLessThan(25);
  });

  it("only grows when characters are added", () => {
    let previous = 0;
    for (const p of ["t", "tR", "tR8", "tR8#", "tR8#m", "tR8#mK", "tR8#mK2"]) {
      expect(bits(p)).toBeGreaterThan(previous);
      previous = bits(p);
    }
  });
});
