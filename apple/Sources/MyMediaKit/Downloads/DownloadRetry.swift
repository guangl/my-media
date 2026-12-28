import Foundation
import MediaTransferCore
import MyMediaTransport

extension DownloadStore {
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
