import WebKit

@MainActor
final class WebMediaRestoreMessages: NSObject, WKScriptMessageHandlerWithReply {
  weak var media: WebMedia?

  init(media: WebMedia) {
    self.media = media
  }

  func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) async -> (Any?, String?) {
    (media?.restoreReply(message), nil)
  }
}

@MainActor
final class WebMediaMessages: NSObject, WKScriptMessageHandler {
  weak var media: WebMedia?

  init(media: WebMedia) {
    self.media = media
  }

  func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
    media?.received(message.body, frame: message.frameInfo, webView: message.webView)
  }
}
