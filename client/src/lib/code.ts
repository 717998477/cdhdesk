// 控制码的码表：6 位字符，和 airhand_proto::CODE_ALPHABET 是同一张表。
//
// 控制码在协议里是数字，这里换成 36 个符号（数字 0-9 + 26 个字母，每个都独立）：
// 6 位 36 进制正好表示整个码值范围，和码值一一对应，所以服务端、数据库、旧的配对记录都不用动。
const CODE_ALPHABET = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
/** 码表进位 */
const CODE_RADIX = CODE_ALPHABET.length;

/** 用户输入的码表字符 → 服务器认的码值（不合法的字符跳过） */
export function codeToNumber(input: string): number {
  let v = 0;
  for (const ch of codeChars(input)) {
    const i = CODE_ALPHABET.indexOf(ch);
    v = v * CODE_RADIX + (i < 0 ? 0 : i);
  }
  return v;
}

/** 只保留码表里的字符（输入框里用）：数字、字母都一样用，大小写不敏感（只转大写，不做任何替换） */
export function codeChars(text: string): string {
  return text
    .toUpperCase()
    .replace(/[^0-9A-Z]/g, "")
    .slice(0, 6);
}
