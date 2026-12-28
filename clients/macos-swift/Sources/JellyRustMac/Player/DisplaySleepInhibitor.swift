import Foundation
import IOKit.pwr_mgt

/// Prevents macOS screen dimming, display sleep, and App Nap while video is actively playing.
final class DisplaySleepInhibitor {
    private let lock = NSLock()
    private var assertionID: IOPMAssertionID = 0
    private var hasIOPMAssertion: Bool = false
    private var processActivity: NSObjectProtocol? = nil

    func setActive(_ active: Bool, reason: String = "JellyRust sedang memutar video") {
        if active {
            acquire(reason: reason)
        } else {
            release()
        }
    }

    private func acquire(reason: String) {
        lock.lock()
        defer { lock.unlock() }

        if !hasIOPMAssertion {
            var id: IOPMAssertionID = 0
            let status = IOPMAssertionCreateWithName(
                kIOPMAssertionTypePreventUserIdleDisplaySleep as CFString,
                IOPMAssertionLevel(kIOPMAssertionLevelOn),
                reason as CFString,
                &id
            )
            if status == kIOReturnSuccess {
                assertionID = id
                hasIOPMAssertion = true
            }
        }

        if processActivity == nil {
            processActivity = ProcessInfo.processInfo.beginActivity(
                options: [.idleDisplaySleepDisabled, .idleSystemSleepDisabled],
                reason: reason
            )
        }
    }

    func release() {
        lock.lock()
        defer { lock.unlock() }

        if hasIOPMAssertion {
            IOPMAssertionRelease(assertionID)
            assertionID = 0
            hasIOPMAssertion = false
        }

        if let activity = processActivity {
            ProcessInfo.processInfo.endActivity(activity)
            processActivity = nil
        }
    }

    deinit {
        release()
    }
}
