// Runs another program without a window, as Claude does with NexaJot. With "again" it
// starts it again whenever it ends. Only for the tests.
import Foundation

let program = URL(fileURLWithPath: CommandLine.arguments[1])
let again = CommandLine.arguments[2] == "again"
var running: Process?

func start() {
    let process = Process()
    process.executableURL = program
    process.arguments = ["--mcp"]
    process.standardInput = Pipe()
    process.standardOutput = Pipe()
    process.terminationHandler = { _ in
        if again { DispatchQueue.main.asyncAfter(deadline: .now() + 0.3, execute: start) }
    }
    try! process.run()
    running = process
}

start()
dispatchMain()
