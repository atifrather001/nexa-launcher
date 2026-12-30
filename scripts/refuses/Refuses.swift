// An app with unsaved work: it won't quit when asked. Only for the Check workflow.
import AppKit

class Work: NSObject, NSApplicationDelegate {
    func applicationShouldTerminate(_ app: NSApplication) -> NSApplication.TerminateReply { .terminateCancel }
}

let work = Work()
let app = NSApplication.shared
app.setActivationPolicy(.regular)
app.delegate = work
let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 300, height: 200), styleMask: [.titled, .closable], backing: .buffered, defer: false)
window.makeKeyAndOrderFront(nil)
app.run()
