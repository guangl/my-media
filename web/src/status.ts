export function describe(value: string) {
  switch (value) {
    case "connected":
      return ["已连接", "数据库已响应连接测试。"];
    case "unconfigured":
      return ["待配置", "在服务端设置 MYMEDIA_DATABASE_URL 后重启服务。"];
    case "busy":
      return ["繁忙", "当前没有空闲的前台请求名额，请稍后再试。"];
    case "unavailable":
      return ["连接失败", "检查数据库地址、访问权限和网络连接。"];
    default:
      return ["未知", "未收到可识别的数据库状态。"];
  }
}
