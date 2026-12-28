export function describe(value: string) {
  switch (value) {
    case "connected":
      return ["已连接", "数据库已响应连接测试。"];
    case "unconfigured":
      return ["待配置", "打开配置向导，连接片屿专用数据库。"];
    case "busy":
      return ["繁忙", "当前没有空闲的前台请求名额，请稍后再试。"];
    case "unavailable":
      return ["连接失败", "检查数据库地址、访问权限和网络连接。"];
    case "incompatible":
      return ["不兼容", "请检查服务版本。旧开发库需先备份，再用新的空库初始化。"];
    default:
      return ["未知", "未收到可识别的数据库状态。"];
  }
}

export function mediaRate(measured?: number | null, source?: number) {
  if (measured && measured > 0) return "播放码率 " + (measured / 1e6).toFixed(2) + " Mbps";
  if (source && source > 0) return "片源平均码率 " + (source / 1e6).toFixed(2) + " Mbps";
  return "码率未知";
}

export function capacity(bytes: number) {
  const unit = bytes >= 2 ** 40 ? 40 : bytes >= 2 ** 30 ? 30 : 20;
  return (
    (bytes / 2 ** unit).toFixed(unit === 40 ? 2 : 1) + { 40: " TiB", 30: " GiB", 20: " MiB" }[unit]
  );
}

export function diskUsage(disk?: { total: number; free: number } | null) {
  if (!disk || !(disk.total > 0) || !(disk.free >= 0 && disk.free <= disk.total)) return null;
  const used = disk.total - disk.free;
  return {
    used: capacity(used),
    free: capacity(disk.free),
    total: capacity(disk.total),
    percent: Math.round((100 * used) / disk.total),
  };
}

// CFNetwork percent-encodes the app name in the User-Agent product token.
export function playbackClient(client: string) {
  return (client || "客户端版本未上报").replace(/^(?:MyMedia|%E7%89%87%E5%B1%BF)(?=\/|$)/i, "片屿");
}
