import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

ApplicationWindow {
    id: win
    width: 920
    height: 680
    minimumWidth: 560
    minimumHeight: 420
    visible: true
    title: "TaskRx"
    color: theme.background

    Material.theme: theme.light ? Material.Light : Material.Dark
    Material.accent: theme.accent
    Material.background: theme.background
    Material.foreground: theme.foreground

    readonly property bool rightToLeft: theme.rightToLeft
    readonly property var snap: bridge.state || ({})
    readonly property var badges: snap.badges || ({})
    readonly property bool signedIn: bridge.phase === "signed_in"
    readonly property bool typing: win.activeFocusItem !== null
                                   && (win.activeFocusItem instanceof TextInput
                                       || win.activeFocusItem instanceof TextEdit)

    function counted(label, count) {
        return count > 0 ? (label + " " + count) : label
    }

    Shortcut { sequence: "Ctrl+Q"; onActivated: Qt.quit() }
    Shortcut { sequence: "Ctrl+W"; onActivated: win.close() }
    Shortcut { sequence: "Ctrl+R"; onActivated: { theme.refresh(); bridge.tick() } }
    Shortcut { sequence: "F1"; onActivated: helpOverlay.opened ? helpOverlay.close() : helpOverlay.open() }
    Shortcut { sequence: "?"; enabled: !win.typing; onActivated: helpOverlay.opened ? helpOverlay.close() : helpOverlay.open() }
    Shortcut { sequence: "1"; enabled: win.signedIn && !win.typing && !helpOverlay.opened; onActivated: bridge.switchScreen("today") }
    Shortcut { sequence: "2"; enabled: win.signedIn && !win.typing && !helpOverlay.opened; onActivated: bridge.switchScreen("catch_up") }
    Shortcut { sequence: "3"; enabled: win.signedIn && !win.typing && !helpOverlay.opened; onActivated: bridge.switchScreen("backlog") }
    Shortcut { sequence: "4"; enabled: win.signedIn && !win.typing && !helpOverlay.opened; onActivated: bridge.switchScreen("proposals") }
    Shortcut { sequence: "5"; enabled: win.signedIn && !win.typing && !helpOverlay.opened; onActivated: bridge.switchScreen("reminders") }
    Shortcut { sequence: "6"; enabled: win.signedIn && !win.typing && !helpOverlay.opened; onActivated: bridge.switchScreen("add") }
    Shortcut {
        sequence: "Escape"
        enabled: !helpOverlay.opened && !rescheduleDialog.opened
                 && (win.typing || (bridge.screen === "backlog" && !!(win.snap.backlog && win.snap.backlog.timing)))
        onActivated: {
            if (win.typing && win.activeFocusItem) {
                win.activeFocusItem.focus = false
            } else if (bridge.screen === "backlog" && win.snap.backlog && win.snap.backlog.timing) {
                bridge.dispatch({
                    type: "toggle_timing",
                    reminder_id: win.snap.backlog.timing.reminder_id
                })
            }
        }
    }

    Item {
        anchors.fill: parent
        LayoutMirroring.enabled: win.rightToLeft
        LayoutMirroring.childrenInherit: true

        ColumnLayout {
            anchors.fill: parent
            spacing: 0

            // Auth phases: Starting, SigningIn, SignedOut
            AuthView {
                visible: !win.signedIn
                Layout.fillWidth: true
                Layout.fillHeight: true
                phase: {
                    if (bridge.phase === "signing_in")
                        return "SigningIn"
                    if (bridge.phase === "signed_out")
                        return "SignedOut"
                    return "Starting"
                }
                problem: win.snap.auth_error || ""
                onSignInRequested: bridge.signIn()
                onCancelSignInRequested: bridge.cancelSignIn()
            }

            // Signed-in navigation bar
            RowLayout {
                visible: win.signedIn
                Layout.fillWidth: true
                Layout.leftMargin: 24
                Layout.rightMargin: 24
                Layout.topMargin: 18
                Layout.bottomMargin: 8
                spacing: 8

                StyledButton {
                    objectName: "navToday"
                    primary: bridge.screen === "today"
                    text: "Today"
                    onClicked: bridge.switchScreen("today")
                }

                StyledButton {
                    objectName: "navCatchUp"
                    primary: bridge.screen === "catch_up"
                    text: win.counted("Catch up", win.badges.catch_up || 0)
                    onClicked: bridge.switchScreen("catch_up")
                }

                StyledButton {
                    objectName: "navBacklog"
                    primary: bridge.screen === "backlog"
                    text: win.counted("Backlog", win.badges.backlog || 0)
                    onClicked: bridge.switchScreen("backlog")
                }

                StyledButton {
                    objectName: "navProposals"
                    primary: bridge.screen === "proposals"
                    text: win.counted("Notices", win.badges.proposals || 0)
                    onClicked: bridge.switchScreen("proposals")
                }

                StyledButton {
                    objectName: "navReminders"
                    primary: bridge.screen === "reminders"
                    text: "Reminders"
                    onClicked: bridge.switchScreen("reminders")
                }

                StyledButton {
                    objectName: "navAdd"
                    primary: bridge.screen === "add"
                    text: "Add"
                    onClicked: bridge.switchScreen("add")
                }

                Item { Layout.fillWidth: true }

                StyledButton {
                    objectName: "shortcutsButton"
                    text: "?"
                    compact: true
                    onClicked: helpOverlay.open()
                }

                StyledButton {
                    objectName: "signOutButton"
                    text: "Sign out"
                    onClicked: bridge.signOut()
                }
            }

            // Offline / auth renewal banner
            Rectangle {
                id: offlineBanner
                objectName: "offlineBanner"
                visible: win.signedIn && (!!win.snap.connection_status || !bridge.connected)
                Layout.fillWidth: true
                Layout.leftMargin: 24
                Layout.rightMargin: 24
                Layout.bottomMargin: 8
                implicitHeight: offlineLabel.implicitHeight + 14
                radius: Math.min(8, theme.radius)
                color: theme.surface
                border.width: 1
                border.color: theme.warning

                Label {
                    id: offlineLabel
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    anchors.topMargin: 7
                    anchors.bottomMargin: 7
                    text: win.snap.connection_status || "Reconnecting to the server…"
                    font.pixelSize: 12
                    font.bold: true
                    color: theme.warning
                    wrapMode: Text.Wrap
                }
            }

            // Decode / server refusal banner
            Rectangle {
                objectName: "problemBanner"
                visible: win.signedIn && !!win.snap.problem
                Layout.fillWidth: true
                Layout.leftMargin: 24
                Layout.rightMargin: 24
                Layout.bottomMargin: 8
                implicitHeight: problemLabel.implicitHeight + 14
                radius: Math.min(8, theme.radius)
                color: theme.surface
                border.width: 1
                border.color: theme.danger

                Label {
                    id: problemLabel
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    anchors.topMargin: 7
                    anchors.bottomMargin: 7
                    text: win.snap.problem || ""
                    font.pixelSize: 12
                    color: theme.danger
                    wrapMode: Text.Wrap
                }
            }

            // Loading state before first Reminders+Instances arrive
            Item {
                visible: win.signedIn && !bridge.hasData
                Layout.fillWidth: true
                Layout.fillHeight: true

                ColumnLayout {
                    anchors.centerIn: parent
                    width: Math.min(parent.width - 48, 420)
                    spacing: 8

                    Label {
                        Layout.fillWidth: true
                        horizontalAlignment: Text.AlignHCenter
                        text: "Loading your day"
                        font.pixelSize: 22
                        font.bold: true
                        color: theme.foreground
                    }

                    Label {
                        Layout.fillWidth: true
                        horizontalAlignment: Text.AlignHCenter
                        text: win.snap.loading_message || "Reaching the server…"
                        font.pixelSize: 14
                        color: theme.textSecondary
                        wrapMode: Text.Wrap
                    }
                }
            }

            // Main scrollable screen content
            ScrollView {
                id: scroller
                visible: win.signedIn && bridge.hasData
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                ScrollBar.horizontal.policy: ScrollBar.AlwaysOff

                Item {
                    width: scroller.availableWidth
                    implicitHeight: screenHost.implicitHeight + 28

                    ColumnLayout {
                        id: screenHost
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.top: parent.top
                        anchors.leftMargin: 24
                        anchors.rightMargin: 24
                        anchors.topMargin: 4
                        anchors.bottomMargin: 24
                        spacing: 0

                        TodayView {
                            visible: bridge.screen === "today"
                            Layout.fillWidth: true
                            today: win.snap.today || ({})
                            badges: win.badges
                            connected: bridge.connected
                            onRescheduleRequested: function(row) {
                                rescheduleDialog.openFor(row)
                            }
                        }

                        CatchUpView {
                            visible: bridge.screen === "catch_up"
                            Layout.fillWidth: true
                            catchUp: win.snap.catch_up || ({})
                            connected: bridge.connected
                        }

                        BacklogView {
                            visible: bridge.screen === "backlog"
                            Layout.fillWidth: true
                            backlog: win.snap.backlog || ({})
                            connected: bridge.connected
                        }

                        ProposalsView {
                            visible: bridge.screen === "proposals"
                            Layout.fillWidth: true
                            proposals: win.snap.proposals || ({})
                            connected: bridge.connected
                        }

                        RemindersView {
                            visible: bridge.screen === "reminders"
                            Layout.fillWidth: true
                            reminders: win.snap.reminders || ({})
                            connected: bridge.connected
                        }

                        AddView {
                            visible: bridge.screen === "add"
                            Layout.fillWidth: true
                            add: win.snap.add || ({})
                            connected: bridge.connected
                        }
                    }
                }
            }

            // Bottom Toast bar
            Rectangle {
                id: toastBar
                objectName: "toastBar"
                visible: !!(win.snap.toast)
                Layout.fillWidth: true
                implicitHeight: Math.max(36, toastLabel.implicitHeight + 16)
                color: (win.snap.toast && win.snap.toast.failed) ? theme.danger : theme.surface
                border.width: (win.snap.toast && win.snap.toast.failed) ? 0 : 1
                border.color: theme.border

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 24
                    anchors.rightMargin: 24
                    spacing: 12

                    Label {
                        id: toastLabel
                        Layout.fillWidth: true
                        text: win.snap.toast ? (win.snap.toast.text || "") : ""
                        font.pixelSize: 13
                        color: (win.snap.toast && win.snap.toast.failed) ? theme.dangerForeground : theme.foreground
                        wrapMode: Text.Wrap
                    }

                    StyledButton {
                        compact: true
                        text: "Dismiss"
                        onClicked: bridge.dismissToast()
                    }
                }
            }
        }
    }

    ShortcutsOverlay {
        id: helpOverlay
        rightToLeft: win.rightToLeft
    }

    RescheduleDialog {
        id: rescheduleDialog
        rightToLeft: win.rightToLeft
    }
}
