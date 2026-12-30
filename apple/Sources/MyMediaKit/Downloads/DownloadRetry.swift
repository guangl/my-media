import Foundation
import MediaTransferCore
import MyMediaTransport

extension DownloadStore {
  static func failureMessage(_ error: Error) -> String {
    if let rpc = error as? ConnectError, rpc.code == .invalidArgument,
      let message = rpc.message, !message.isEmpty
    {
      return message
    }
    if let code = (error as? URLError)?.code {
      switch code {
      case .cannotWriteToFile, .cannotCreateFile:
        return "无法写入文件，请检查本机剩余空间。"
      case .badServerResponse:
        return "文件校验失败，请重试。"
      default: break
      }
    }
    return "下载中断，请重试。"
  }

  // Older servers report exhausted conversion slots as invalid_argument.
  static func conversionBusy(_ error: Error) -> Bool {
    guard let rpc = error as? ConnectError else { return false }
    return rpc.code == .invalidArgument && rpc.message == "兼容转换繁忙，请稍后重试"
  }

  static func transient(_ error: Error) -> Bool {
    if conversionBusy(error) || MediaTransfer.transient(error) { return true }
    guard let rpc = error as? ConnectError else { return false }
    if let cause = rpc.exception as? URLError { return MediaTransfer.transient(cause) }
    return [.unavailable, .deadlineExceeded].contains(rpc.code)
  }
}
