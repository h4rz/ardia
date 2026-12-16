import AppleArchive
import ArdiaPasswords
import CryptoKit
import Darwin
import Foundation
import os
import System

enum VoiceDownload {
  static let url = URL(string: "https://github.com/ardia-browser/ardia-voices/releases/download/phonon-31m-en-v0.7.1/phonon-31m-en.aar")!
  static let bytes = 132_936_282
  static let sha256 = "f72408f24f92dd92682819709aaca0d525d5f2fcea26243be90063e9d9df6579"
  static let manifestSha256 = "cfff474c3262b3d10000537df58616b1e65a38b61161b29e3df07f5609a69985"

  enum Problem: Error {
    case status(Int)
    case wrongSize(Int)
    case wrongHash
    case unreadable
    case noModels
  }

  static let folderName = "TalkToMe"
  static let markerName = "voice.sha256"
  static let incomingPrefix = "TalkToMe-incoming-"

  private struct Manifest: Decodable {
    struct File: Decodable {
      let path, sha256: String
      let size: Int
    }
    let files: [File]
  }

  private struct Identity: Equatable, Sendable {
    let size: Int
    let modified: Date
    let inode: UInt64
  }

  private typealias Layout = (files: [Manifest.File], directories: Set<String>, identity: [String: Identity])
  private static let verified = OSAllocatedUnfairLock<[String: Identity]?>(initialState: nil)

  static var support: URL {
    FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
  }

  static var folder: URL {
    support.appending(path: folderName, directoryHint: .isDirectory)
  }

  static func installed() -> URL? {
    (try? layout(folder, staged: false)) == nil ? nil : folder
  }

  static func verifiedInstallation() -> URL? {
    (try? verifyModels(folder, staged: false)) == nil ? nil : folder
  }

  private static func type(_ url: URL) -> FileAttributeType? {
    try? FileManager.default.attributesOfItem(atPath: url.path)[.type] as? FileAttributeType
  }

  private static func layout(_ root: URL, staged: Bool) throws -> Layout {
    guard type(support) == .typeDirectory, type(root) == .typeDirectory,
          let data = RegularFile.read(root.appending(path: "bundle.json"), limit: 64 << 10),
          SHA256.hash(data: data).map({ String(format: "%02x", $0) }).joined() == manifestSha256,
          let manifest = try? JSONDecoder().decode(Manifest.self, from: data) else { throw Problem.noModels }
    var sizes = ["bundle.json": data.count]
    if !staged {
      guard let marker = RegularFile.read(root.appending(path: markerName), limit: 256),
            String(decoding: marker, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines) == sha256 else { throw Problem.noModels }
      sizes[markerName] = marker.count
    }
    var directories = Set<String>()
    for file in manifest.files {
      let parts = file.path.components(separatedBy: "/")
      guard file.path != markerName, !file.path.contains("\0"), sizes[file.path] == nil,
            parts.allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." }) else { throw Problem.noModels }
      sizes[file.path] = file.size
      for end in 1..<parts.count { directories.insert(parts[..<end].joined(separator: "/")) }
    }
    var identity = [String: Identity]()
    var pending = [""]
    while let prefix = pending.popLast() {
      for name in try FileManager.default.contentsOfDirectory(atPath: root.appending(path: prefix).path) {
        let path = prefix + name
        let attributes = try FileManager.default.attributesOfItem(atPath: root.appending(path: path).path)
        let kind = attributes[.type] as? FileAttributeType
        if kind == .typeDirectory, directories.contains(path) {
          pending.append(path + "/")
          continue
        }
        guard kind == .typeRegular, let size = attributes[.size] as? NSNumber,
              sizes.removeValue(forKey: path) == size.intValue,
              let modified = attributes[.modificationDate] as? Date,
              let inode = attributes[.systemFileNumber] as? NSNumber else { throw Problem.noModels }
        if path != markerName { identity[path] = Identity(size: size.intValue, modified: modified, inode: inode.uint64Value) }
      }
    }
    guard sizes.isEmpty else { throw Problem.noModels }
    return (manifest.files, directories, identity)
  }

  private static func verifyModels(_ root: URL, staged: Bool) throws -> Layout {
    let before = try layout(root, staged: staged)
    if !staged, verified.withLock({ $0 == before.identity }) { return before }
    for file in before.files {
      try verify(root.appending(path: file.path), size: file.size, expected: file.sha256)
    }
    guard try layout(root, staged: staged).identity == before.identity else { throw Problem.noModels }
    verified.withLock { $0 = before.identity }
    return before
  }

  static func removeOutdated() {
    guard type(support) == .typeDirectory, type(folder) != nil, installed() == nil else { return }
    try? FileManager.default.removeItem(at: folder)
  }

  static func remove() {
    guard type(support) == .typeDirectory else { return }
    try? FileManager.default.removeItem(at: folder)
    removeIncoming()
  }

  static func removeIncoming() {
    guard type(support) == .typeDirectory else { return }
    let names = (try? FileManager.default.contentsOfDirectory(atPath: support.path)) ?? []
    for name in names where name.hasPrefix(incomingPrefix) {
      try? FileManager.default.removeItem(at: support.appending(path: name, directoryHint: .isDirectory))
    }
  }

  static func fetch(progress: @escaping @Sendable (Double) -> Void) async throws {
    if type(support) == nil { try FileManager.default.createDirectory(at: support, withIntermediateDirectories: true) }
    guard type(support) == .typeDirectory else { throw Problem.unreadable }
    let incoming = support.appending(path: incomingPrefix + UUID().uuidString, directoryHint: .isDirectory)
    removeIncoming()
    try FileManager.default.createDirectory(at: incoming, withIntermediateDirectories: false)
    try excludeFromBackup(incoming)
    defer { try? FileManager.default.removeItem(at: incoming) }
    let archive = incoming.appending(path: url.lastPathComponent)
    try await VoiceTransfer(destination: archive, progress: progress).run(url)
    let work = Task.detached(priority: .userInitiated) { try install(archive, in: incoming) }
    try await withTaskCancellationHandler { try await work.value } onCancel: { work.cancel() }
  }

  static func install(_ archive: URL, in incoming: URL) throws {
    do {
      try verify(archive, size: bytes, expected: sha256)
    } catch {
      try? FileManager.default.removeItem(at: archive)
      throw error
    }
    try Task.checkCancellation()
    let unpacked = incoming.appending(path: "unpacked", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: unpacked, withIntermediateDirectories: true)
    try extract(archive, to: unpacked)
    try? FileManager.default.removeItem(at: archive)
    let staged = unpacked.appending(path: folderName, directoryHint: .isDirectory)
    guard let models = try? verifyModels(staged, staged: true) else { throw Problem.noModels }
    for path in models.identity.keys { try sync(staged.appending(path: path)) }
    let deepestFirst = models.directories.sorted { $0.split(separator: "/").count > $1.split(separator: "/").count }
    for path in deepestFirst { try sync(staged.appending(path: path)) }
    try sync(staged.appending(path: markerName), writing: Data(sha256.utf8))
    try sync(staged)
    try Task.checkCancellation()
    guard type(support) == .typeDirectory else { throw Problem.unreadable }
    if type(folder) == .typeDirectory {
      _ = try FileManager.default.replaceItemAt(folder, withItemAt: staged)
    } else {
      if type(folder) != nil { try FileManager.default.removeItem(at: folder) }
      try FileManager.default.moveItem(at: staged, to: folder)
    }
    try sync(support)
    if Task.isCancelled {
      try? FileManager.default.removeItem(at: folder)
      throw CancellationError()
    }
    try excludeFromBackup(folder)
  }

  private static func sync(_ url: URL, writing data: Data? = nil) throws {
    let flags = data == nil ? O_RDONLY : O_WRONLY | O_CREAT | O_EXCL
    let fd = open(url.path, flags | O_NOFOLLOW | O_NONBLOCK, 0o600)
    guard fd >= 0 else { throw Problem.unreadable }
    let handle = FileHandle(fileDescriptor: fd)
    defer { try? handle.close() }
    if let data { try handle.write(contentsOf: data) }
    guard fcntl(fd, F_FULLFSYNC) == 0 || fsync(fd) == 0 else { throw Problem.unreadable }
  }

  private static func verify(_ url: URL, size: Int, expected: String) throws {
    let fd = open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
    guard fd >= 0 else { throw Problem.unreadable }
    let handle = FileHandle(fileDescriptor: fd)
    defer { try? handle.close() }
    var info = stat()
    guard fstat(fd, &info) == 0, info.st_mode & S_IFMT == S_IFREG else { throw Problem.unreadable }
    guard info.st_size == size else { throw Problem.wrongSize(Int(info.st_size)) }
    var hash = SHA256()
    var count = 0
    while let chunk = try handle.read(upToCount: 4 << 20), !chunk.isEmpty {
      try Task.checkCancellation()
      count += chunk.count
      guard count <= size else { throw Problem.wrongSize(count) }
      hash.update(data: chunk)
    }
    guard count == size else { throw Problem.wrongSize(count) }
    let digest = hash.finalize().map { String(format: "%02x", $0) }.joined()
    guard digest == expected else { throw Problem.wrongHash }
  }

  static func extract(_ archive: URL, to destination: URL) throws {
    guard let file = ArchiveByteStream.fileStream(path: FilePath(archive.path), mode: .readOnly, options: [], permissions: FilePermissions(rawValue: 0o644)) else { throw Problem.unreadable }
    defer { try? file.close() }
    guard let decompressed = ArchiveByteStream.decompressionStream(readingFrom: file) else { throw Problem.unreadable }
    defer { try? decompressed.close() }
    guard let decoded = ArchiveStream.decodeStream(readingFrom: decompressed) else { throw Problem.unreadable }
    defer { try? decoded.close() }
    guard let extracted = ArchiveStream.extractStream(extractingTo: FilePath(destination.path), flags: [.ignoreOperationNotPermitted]) else { throw Problem.unreadable }
    _ = try ArchiveStream.process(readingFrom: decoded, writingTo: extracted)
    try extracted.close()
  }

  static func excludeFromBackup(_ url: URL) throws {
    var url = url
    var values = URLResourceValues()
    values.isExcludedFromBackup = true
    try url.setResourceValues(values)
  }
}

final class VoiceTransfer: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
  private let destination: URL
  private let progress: @Sendable (Double) -> Void
  private let lock = NSLock()
  private var continuation: CheckedContinuation<Void, Error>?
  private var moved: Result<Void, Error>?
  private var reported = -1.0

  init(destination: URL, progress: @escaping @Sendable (Double) -> Void) {
    self.destination = destination
    self.progress = progress
  }

  func run(_ url: URL) async throws {
    let configuration = URLSessionConfiguration.default
    configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
    configuration.urlCache = nil
    let session = URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
    let task = session.downloadTask(with: url)
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
        lock.withLock { self.continuation = continuation }
        task.resume()
        if Task.isCancelled { task.cancel() }
      }
    } onCancel: {
      task.cancel()
    }
  }

  func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData bytesWritten: Int64, totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64) {
    let total = totalBytesExpectedToWrite > 0 ? Double(totalBytesExpectedToWrite) : Double(VoiceDownload.bytes)
    let fraction = min(1, Double(totalBytesWritten) / total)
    let report = lock.withLock {
      guard fraction - reported >= 0.005 || fraction == 1 else { return false }
      reported = fraction
      return true
    }
    if report { progress(fraction) }
  }

  func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {
    let result = Result<Void, Error> {
      if let status = (downloadTask.response as? HTTPURLResponse)?.statusCode, !(200..<300).contains(status) { throw VoiceDownload.Problem.status(status) }
      try? FileManager.default.removeItem(at: destination)
      try FileManager.default.moveItem(at: location, to: destination)
    }
    lock.withLock { moved = result }
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    session.finishTasksAndInvalidate()
    let (continuation, moved) = lock.withLock {
      defer { self.continuation = nil }
      return (self.continuation, self.moved)
    }
    if let error {
      continuation?.resume(throwing: error)
    } else {
      continuation?.resume(with: moved ?? .failure(VoiceDownload.Problem.unreadable))
    }
  }
}
