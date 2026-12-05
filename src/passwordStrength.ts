/**
 * Rough estimate of how hard a master password is to guess, for the meter shown where one is
 * chosen. It never blocks a password: the vault file can be attacked offline, so the user
 * should see the estimate, but the choice is theirs.
 *
 * The number is an upper bound on purpose-built guessing, not a measurement: it knows a few
 * very common passwords, repeated and sequential characters, and phrases made of words, and
 * nothing else about how people pick passwords.
 */

export type StrengthLevel = 0 | 1 | 2 | 3;

export interface PasswordStrength {
  /** Estimated entropy in bits. */
  bits: number;
  /** 0 very weak, 1 weak, 2 reasonable, 3 strong. */
  level: StrengthLevel;
}

/** Bits from which each level starts. Argon2id makes every guess cost about 0.2 s of one core
 *  and 64 MiB; below ~40 bits a rented cluster still gets through in days. */
const LEVEL_FLOORS = [0, 40, 60, 80] as const;

/** What one word of a phrase is worth: a pick from a list of a few thousand. */
const BITS_PER_WORD = 12;

const COMMON = new Set([
  "password", "passw0rd", "senha", "senha123", "minhasenha", "123456", "1234567", "12345678",
  "123456789", "1234567890", "qwerty", "qwertyuiop", "asdfgh", "abc123", "111111", "000000",
  "iloveyou", "teamo", "admin", "letmein", "welcome", "monkey", "dragon", "master", "mestra",
  "brasil", "flamengo", "corinthians", "palmeiras", "anote", "segredo", "secret", "mudar123",
]);

const KEYBOARD_ROWS = ["qwertyuiop", "asdfghjkl", "zxcvbnm", "1234567890"];

function poolSize(password: string): number {
  let pool = 0;
  if (/[a-z]/.test(password)) pool += 26;
  if (/[A-Z]/.test(password)) pool += 26;
  if (/[0-9]/.test(password)) pool += 10;
  if (/[^a-zA-Z0-9\u0080-￿]/.test(password)) pool += 33;
  if (/[\u0080-￿]/.test(password)) pool += 40;
  return Math.max(pool, 1);
}

/** Whether `current` just continues what `previous` started: same key, next in the alphabet
 *  or in the digits, or the neighbour on a keyboard row. */
function isPredictable(previous: string, current: string): boolean {
  const a = previous.toLowerCase();
  const b = current.toLowerCase();
  if (a === b) return true;
  if (Math.abs(a.charCodeAt(0) - b.charCodeAt(0)) === 1 && /[a-z0-9]/.test(a) && /[a-z0-9]/.test(b)) {
    return true;
  }
  return KEYBOARD_ROWS.some((row) => {
    const i = row.indexOf(a);
    return i >= 0 && (row[i + 1] === b || row[i - 1] === b);
  });
}

export function estimatePasswordStrength(password: string): PasswordStrength {
  if (!password) return { bits: 0, level: 0 };

  const chars = Array.from(password);
  const perChar = Math.log2(poolSize(password));
  let bits = 0;
  chars.forEach((ch, i) => {
    bits += i > 0 && isPredictable(chars[i - 1], ch) ? 1 : perChar;
  });

  // A phrase is as strong as the number of words in it, however many letters they have
  const words = password.trim().split(/[\s\-_.,;:]+/).filter(Boolean);
  if (words.length >= 2 && words.every((w) => /^\p{L}+$/u.test(w))) {
    bits = Math.min(bits, words.length * BITS_PER_WORD);
  }

  const bare = password.toLowerCase().replace(/[^a-z0-9]/g, "");
  if (COMMON.has(password.toLowerCase()) || COMMON.has(bare)) {
    bits = Math.min(bits, 8);
  }

  bits = Math.round(bits);
  let level: StrengthLevel = 0;
  LEVEL_FLOORS.forEach((floor, i) => {
    if (bits >= floor) level = i as StrengthLevel;
  });
  return { bits, level };
}
