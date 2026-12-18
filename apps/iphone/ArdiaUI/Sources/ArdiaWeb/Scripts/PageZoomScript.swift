import ArdiaShell
import Foundation

nonisolated public enum PageZoomScript {
  public static let worldName = "ArdiaPageZoom"
  static let sheetKey = "__ardiaPageZoomSheet"

  public static func site(_ host: String?) -> String {
    guard let host else { return "" }
    return SiteStore.normalize(host)
  }

  public static func script(host: String?, scale: Double) -> String {
    let level = PageZoom(scale: scale).scale
    let quotedSite = quoted(site(host))
    return """
      (function () {
        var site = \(quotedSite);
        if (!site) return;
        var current = String(location.hostname || '').toLowerCase().replace(/^[.\\s]+|[.\\s]+$/g, '').replace(/^www\\./, '');
        if (current !== site) return;
        var level = \(level);
        var css = level === 1 ? '' : 'html{zoom:' + level + ' !important}html,body{min-width:0 !important}';
        var sheet = document.\(sheetKey);
        if (!sheet) {
          if (!css) return;
          sheet = new CSSStyleSheet();
          document.\(sheetKey) = sheet;
        }
        sheet.replaceSync(css);
        if (document.adoptedStyleSheets.indexOf(sheet) < 0) {
          document.adoptedStyleSheets = document.adoptedStyleSheets.concat([sheet]);
        }
      })();
      """
  }

  private static func quoted(_ text: String) -> String {
    guard let data = try? JSONSerialization.data(withJSONObject: [text]),
      let array = String(data: data, encoding: .utf8)
    else { return "\"\"" }
    return String(array.dropFirst().dropLast())
  }
}
