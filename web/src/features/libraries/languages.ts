const languages = [
  ["zh-CN", "简体中文（中国大陆）"],
  ["zh-TW", "繁體中文（台灣）"],
  ["zh-HK", "繁體中文（香港）"],
  ["en-US", "英语（美国）"],
  ["en-GB", "英语（英国）"],
  ["ja-JP", "日语"],
  ["ko-KR", "韩语"],
  ["fr-FR", "法语"],
  ["de-DE", "德语"],
  ["es-ES", "西班牙语"],
  ["it-IT", "意大利语"],
  ["pt-BR", "葡萄牙语（巴西）"],
  ["ru-RU", "俄语"],
  ["th-TH", "泰语"],
  ["hi-IN", "印地语"],
].map(([value, label]) => ({ value, label }));
export function languageOptions(current: string) {
  return languages.some((item) => item.value === current)
    ? languages
    : [...languages, { value: current, label: current }];
}
