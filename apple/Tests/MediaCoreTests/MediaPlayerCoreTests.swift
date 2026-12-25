import AVFoundation
import Foundation
import MediaPlayerCore
import Testing

@Test @MainActor func detachedPlayerUsesNativeItemsForFilesAndPlaylists() throws {
  let url = try #require(URL(string: "https://example.invalid/watch/film.M3U8?id=1"))
  let buffer = DirectBuffer(origin: url, duration: 12, capacity: 4 << 20, mode: "memory")
  defer { buffer.stop() }
  for source in [MediaSource(url: url), MediaSource(url: URL(filePath: "/local/file.mp4"))] {
    let item = source.item(buffer: buffer, forwardSeconds: 6)
    #expect((item.asset as? AVURLAsset)?.url == source.url)
    #expect(item.preferredForwardBufferDuration == 6)
  }
  #expect(MediaSource(url: url).delivery == .hls)
  #expect(MediaSource(url: url.deletingPathExtension()).delivery == .progressive)
}

@Test func captionFormatsSeparateFilesAndStreamCodecs() {
  for (filename, codec) in [
    ("x.SRT", "subrip"), ("x.VTT", "webvtt"), ("x.SSA", "ass"),
    ("x.ass", "ssa"), ("x.SUP", "hdmv_pgs_subtitle"), ("x.IDX", "dvd_subtitle"),
  ] {
    #expect(CaptionFormat(filename: filename) == CaptionFormat(codec: codec))
  }
  #expect(CaptionFormat(filename: "x.sub") == nil)
  #expect(CaptionFormat(filename: "x.mks")?.isText == false)
  #expect(CaptionFormat(filename: "x.sup")?.fileLimit == 128 << 20)
  #expect(CaptionFormat(filename: "x.idx")?.fileLimit == 8 << 20)
  #expect(CaptionFormat(codec: "mov_text")?.isPlain == true)
  #expect(CaptionFormat(codec: "ass")?.isPlain == false)
  #expect(CaptionFormat(codec: "unknown") == nil)
}
