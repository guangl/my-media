import Foundation

struct BufferPolicy {
  var limitMiB: Int
  var speed: Double
  var bitrate: Double
  var throughput: Double
  var forwardMiB: Int { limitMiB * 8 / 10 }
  var forwardSeconds: Double {
    // AVPlayer measures media time. Keep five minutes of viewing within the server budget.
    guard bitrate.isFinite, bitrate > 0 else { return 18 * speed }
    let budget = Double(forwardMiB) * 1_048_576 * 8 / bitrate
    return min(budget, 300 * speed)
  }
  func diagnosis(waiting: Bool, offline: Bool, buffer: Double, reachable: Bool?) -> String? {
    guard waiting else { return nil }
    if offline { return "正在读取本机副本。请检查文件是否完整或尝试其他版本。" }
    if reachable == false { return "播放服务未响应。请检查网络和 NAS 上的源文件。" }
    if buffer >= max(2, 2 * speed) {
      return "已有可播放缓冲，可能正在等待解码或渲染。请检查丢帧或降低倍速。"
    }
    if throughput > 0 && throughput < bitrate * speed {
      return "当前传输速度低于播放需求。请降低倍速或切换较低码率版本。"
    }
    if throughput == 0 { return "尚未收到媒体数据。可测速检查网络，或查看 NAS 读取状态。" }
    return "正在补充播放缓冲。若频繁中断，可调高缓存上限。"
  }

  func canPreload(remaining: Double, buffer: Double) -> Bool {
    remaining > 1 && remaining < 30 && buffer + 0.25 >= min(remaining, 8 * speed)
      && (buffer + 0.25 >= remaining || (bitrate > 0 && throughput > bitrate * speed * 1.5))
  }
}
