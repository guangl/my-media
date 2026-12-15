export function describe(value: string) {
  switch (value) {
    case "connected":
      return ["已连接", "数据库已响应连接测试。"];
    case "unconfigured":
      return ["待配置", "打开配置向导，连接 MyMedia 专用数据库。"];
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
