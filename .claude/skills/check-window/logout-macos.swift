// Sends the program the event to quit that macOS sends when the user logs out, with its reason ('why?' = 'rlgo').
// Usage: swift logout-macos.swift <pid>
import Foundation

func code(_ text: String) -> FourCharCode { text.utf8.reduce(0) { $0 << 8 | FourCharCode($1) } }
let target = NSAppleEventDescriptor(processIdentifier: pid_t(CommandLine.arguments[1])!)
let event = NSAppleEventDescriptor(
    eventClass: code("aevt"), eventID: code("quit"), targetDescriptor: target,
    returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
event.setParam(NSAppleEventDescriptor(enumCode: code("rlgo")), forKeyword: code("why?"))
_ = try event.sendEvent(options: [.noReply], timeout: 5)
