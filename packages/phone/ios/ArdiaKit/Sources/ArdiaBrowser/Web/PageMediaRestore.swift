import Foundation

public struct PageMediaRestore: Equatable, Sendable {
  public let url: String
  public let position: Double
  public let duration: Double
  public let hasVideo: Bool
  public let frameOrigin: String?

  public static func played(_ report: PageMediaReport) -> Bool {
    report.plays > 0 || report.playback > 0 || report.state == .playing
  }

  public static func from(_ report: PageMediaReport, position: Double, url: URL?, frameOrigin: String?) -> PageMediaRestore? {
    guard report.state != .none, played(report), let duration = report.duration,
          duration.isFinite, duration > 0, duration <= PageMediaReport.longestDuration,
          position.isFinite, position > 0, position < duration - 0.25, let url = cleanURL(url) else { return nil }
    return PageMediaRestore(url: url, position: position, duration: duration, hasVideo: report.hasVideo, frameOrigin: origin(of: frameOrigin))
  }

  public static func cleanURL(_ url: URL?) -> String? {
    guard let raw = url?.absoluteString, origin(of: raw) != nil else { return nil }
    return String(raw.prefix { $0 != "#" })
  }

  public static func origin(of text: String?) -> String? {
    guard let text, text.utf8.count <= 4096, let parts = URLComponents(string: text),
          let scheme = parts.scheme?.lowercased(), scheme == "https" || scheme == "http",
          let host = parts.host?.lowercased(), !host.isEmpty, parts.user == nil, parts.password == nil else { return nil }
    let port = parts.port ?? 0
    let base = "\(scheme)://\(host)"
    return port == 0 || port == (scheme == "https" ? 443 : 80) ? base : "\(base):\(port)"
  }

  public func matchesURL(_ pageURL: URL?) -> Bool {
    Self.cleanURL(pageURL) == url
  }

  public func matches(origin: String?, isMainFrame: Bool, pageURL: URL?) -> Bool {
    guard matchesURL(pageURL), let actual = Self.origin(of: origin) else { return false }
    return actual == (isMainFrame ? Self.origin(of: url) : frameOrigin)
  }

  public var answer: [String: Any] {
    ["url": url, "position": position, "duration": duration, "hasVideo": hasVideo]
  }

  public static let script = """
  (() => {
    const channel = window.webkit?.messageHandlers?.ardiaMediaRestore;
    if (!channel) return;
    const post = channel.postMessage.bind(channel);
    const stop = new AbortController();
    let answer, seeks = 0;
    const finish = () => { answer = null; stop.abort(); };
    const onMedia = async ({ type, target: el }) => {
      if (!(el instanceof HTMLMediaElement) || (!answer && type !== "loadedmetadata")) return;
      answer ??= post({ type: "hello" }).catch(() => null);
      const target = await answer;
      if (stop.signal.aborted) return;
      if (!target) return finish();
      const { url, position, duration, hasVideo } = target;
      try {
        if (window.top.location.href.split("#")[0] !== url) return finish();
      } catch (_) {}
      if (hasVideo !== (el instanceof HTMLVideoElement) || !Number.isFinite(el.duration) ||
          position >= el.duration - 0.25 || Math.abs(el.duration - duration) > Math.max(5, duration * 0.05)) return;
      const reached = () => !el.seeking && Math.abs(el.currentTime - position) <= Math.min(1, position / 4);
      if (!reached()) {
        if (el.seeking || seeks >= 8) return;
        const ranges = el.seekable;
        for (let i = 0; i < ranges.length; i++) {
          if (ranges.start(i) > position || ranges.end(i) < position) continue;
          seeks++;
          try { el.currentTime = position; } catch (_) {}
          break;
        }
      }
      if (!reached()) return;
      finish();
      post({ type: "done" }).catch(() => {});
    };
    const wire = (root) => {
      for (const type of ["loadedmetadata", "progress", "canplay", "seeked"]) {
        root.addEventListener(type, onMedia, { capture: true, passive: true, signal: stop.signal });
      }
    };
    wire(document);
    const attach = Element.prototype.attachShadow;
    Element.prototype.attachShadow = function (init) {
      const root = attach.call(this, init);
      if (!stop.signal.aborted) wire(root);
      return root;
    };
  })();
  """
}
