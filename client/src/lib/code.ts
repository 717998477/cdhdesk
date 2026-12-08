// 控制码的码表：6 位字符，和 airhand_proto::CODE_ALPHABET 是同一张表。
//
// 控制码在协议里是 32 位数字，这里换成 32 个符号（数字 0-9 + 去掉 I/L/O/U 的字母）来显示和输入：
// 6 位字符正好 30 位，和码值一一对应，所以服务端、数据库、旧的配对记录都不用动。
const CODE_ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/** 用户输入的码表字符 → 服务器认的码值（不合法的字符跳过） */
export function codeToNumber(input: string): number {
  let v = 0;
  for (const ch of codeChars(input)) {
    const i = CODE_ALPHABET.indexOf(ch);
    v = (v << 5) | (i < 0 ? 0 : i);
  }
  return v;
}

/** 容易看错的字母归一到码表里（码表没有 I/L/O/U）：I/L→1，O→0，U→V */
const CONFUSABLE: Record<string, string> = { I: "1", L: "1", O: "0", U: "V" };

/** 只保留码表里的字符（输入框里用），大写，看错的字母自动纠正 */
export function codeChars(text: string): string {
  return text
    .toUpperCase()
    .replace(/[^0-9A-Z]/g, "")
    .split("")
    .map((c) => CONFUSABLE[c] ?? c)
    .filter((c) => CODE_ALPHABET.includes(c))
    .join("")
    .slice(0, 6);
}
