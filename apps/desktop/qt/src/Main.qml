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
    readonly property var profiles: snap.profiles || ({})
    readonly property var spacingRules: snap.spacing_rules || ({})
    readonly property var plans: snap.plans || ({})
    readonly property var templates: snap.templates || ({})
    readonly property bool multiProfile: !!(profiles.multi_profile)
    readonly property bool profilesOpen: !!(profiles.panel_open)
    readonly property bool spacingRulesOpen: !!(spacingRules.open)
    readonly property bool plansOpen: !!(plans.open)
    readonly property bool anyModalOpen: helpOverlay.opened || recoveryDialog.opened || profilesDialog.opened || spacingRulesDialog.opened || plansDialog.opened
    readonly property bool signedIn: bridge.phase === "signed_in"
    readonly property bool typing: win.activeFocusItem !== null
                                   && (win.activeFocusItem instanceof TextInput
                                       || win.activeFocusItem instanceof TextEdit)

    onProfilesOpenChanged: {
        if (profilesOpen && !profilesDialog.opened)
            profilesDialog.open()
        else if (!profilesOpen && profilesDialog.opened)
            profilesDialog.close()
    }

    onSpacingRulesOpenChanged: {
        if (spacingRulesOpen && !spacingRulesDialog.opened)
            spacingRulesDialog.open()
        else if (!spacingRulesOpen && spacingRulesDialog.opened)
            spacingRulesDialog.close()
    }

    onPlansOpenChanged: {
        if (plansOpen && !plansDialog.opened)
            plansDialog.open()
        else if (!plansOpen && plansDialog.opened)
            plansDialog.close()
    }

    function counted(label, count) {
        return count > 0 ? (label + " " + count) : label
    }

    Shortcut { sequence: "Ctrl+Q"; onActivated: Qt.quit() }
    Shortcut { sequence: "Ctrl+W"; onActivated: win.close() }
    Shortcut { sequence: "Ctrl+R"; onActivated: { theme.refresh(); bridge.tick() } }
    Shortcut { sequence: "F1"; onActivated: helpOverlay.opened ? helpOverlay.close() : helpOverlay.open() }
    Shortcut { sequence: "?"; enabled: !win.typing; onActivated: helpOverlay.opened ? helpOverlay.close() : helpOverlay.open() }
    Shortcut { sequence: "1"; enabled: win.signedIn && !win.typing && !win.anyModalOpen; onActivated: bridge.switchScreen("today") }
    Shortcut { sequence: "2"; enabled: win.signedIn && !win.typing && !win.anyModalOpen; onActivated: bridge.switchScreen("catch_up") }
    Shortcut { sequence: "3"; enabled: win.signedIn && !win.typing && !win.anyModalOpen; onActivated: bridge.switchScreen("backlog") }
    Shortcut { sequence: "4"; enabled: win.signedIn && !win.typing && !win.anyModalOpen; onActivated: bridge.switchScreen("proposals") }
    Shortcut { sequence: "5"; enabled: win.signedIn && !win.typing && !win.anyModalOpen; onActivated: bridge.switchScreen("reminders") }
    Shortcut { sequence: "6"; enabled: win.signedIn && !win.typing && !win.anyModalOpen; onActivated: bridge.switchScreen("add") }
    Shortcut {
        sequence: "Escape"
        enabled: !win.anyModalOpen && !rescheduleDialog.opened
                 && (win.typing
                     || (bridge.screen === "backlog" && !!(win.snap.backlog && win.snap.backlog.timing))
                     || (bridge.screen === "reminders" && !!(win.snap.reminders && win.snap.reminders.editing)))
        onActivated: {
            if (win.typing && win.activeFocusItem) {
                win.activeFocusItem.focus = false
            } else if (bridge.screen === "backlog" && win.snap.backlog && win.snap.backlog.timing) {
                bridge.dispatch({
                    type: "toggle_timing",
                    reminder_id: win.snap.backlog.timing.reminder_id
                })
            } else if (bridge.screen === "reminders" && win.snap.reminders && win.snap.reminders.editing) {
                bridge.dispatch({
                    type: "toggle_edit_reminder",
                    reminder_id: win.snap.reminders.editing.reminder_id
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

            // Auth phases: Starting, SignedOut
            AuthView {
                visible: !win.signedIn
                Layout.fillWidth: true
                Layout.fillHeight: true
                phase: bridge.phase === "signed_out" ? "SignedOut" : "Starting"
                auth: win.snap.auth || ({})
                problem: win.snap.auth_error || ""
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
                    objectName: "profilesButton"
                    visible: bridge.hasData
                    compact: true
                    primary: win.profilesOpen
                    text: "Profiles"
                    onClicked: bridge.dispatch({ type: "toggle_profiles_panel" })
                }

                StyledButton {
                    objectName: "recoveryKeyButton"
                    compact: true
                    text: "Recovery key"
                    onClicked: recoveryDialog.open()
                }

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

            // Quick profile switcher pills (only shown when > 1 active profile exists)
            RowLayout {
                id: profileSwitcherBar
                objectName: "profileSwitcherBar"
                visible: win.signedIn && bridge.hasData && win.multiProfile
                Layout.fillWidth: true
                Layout.leftMargin: 24
                Layout.rightMargin: 24
                Layout.bottomMargin: 8
                spacing: 8

                Label {
                    text: "Profile"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: 6

                    Repeater {
                        model: (win.profiles && win.profiles.items) ? win.profiles.items.length : 0
                        delegate: StyledButton {
                            required property int index
                            readonly property var profileItem: (win.profiles && win.profiles.items && index < win.profiles.items.length)
                                                               ? win.profiles.items[index]
                                                               : ({})
                            objectName: "profilePill_" + (profileItem.id || "")
                            compact: true
                            primary: !!profileItem.active
                            text: profileItem.name || ""
                            onClicked: bridge.dispatch({
                                type: "switch_profile",
                                profile_id: profileItem.id
                            })
                        }
                    }
                }
            }

            // Offline / pending sync banner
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
                border.color: bridge.connected ? theme.border : theme.warning

                Label {
                    id: offlineLabel
                    objectName: "offlineLabel"
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    anchors.topMargin: 7
                    anchors.bottomMargin: 7
                    text: win.snap.connection_status || "Offline — changes save locally and sync when reconnected"
                    font.pixelSize: 12
                    font.bold: true
                    color: bridge.connected ? theme.textSecondary : theme.warning
                    wrapMode: Text.Wrap
                }
            }

            // Decode / sync warning banner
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

            // Loading state before local EventStore opens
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
                        text: win.snap.loading_message || "Opening local encrypted store…"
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
                            spacingRules: win.spacingRules
                            plans: win.plans
                            multiProfile: win.multiProfile
                            connected: bridge.connected
                        }

                        AddView {
                            visible: bridge.screen === "add"
                            Layout.fillWidth: true
                            add: win.snap.add || ({})
                            profiles: win.profiles
                            templates: win.templates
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

    ProfilesDialog {
        id: profilesDialog
        rightToLeft: win.rightToLeft
        profiles: win.profiles
    }

    SpacingRulesDialog {
        id: spacingRulesDialog
        rightToLeft: win.rightToLeft
        spacingRules: win.spacingRules
    }

    PlansDialog {
        id: plansDialog
        rightToLeft: win.rightToLeft
        plans: win.plans
    }

    Popup {
        id: recoveryDialog
        objectName: "recoveryDialog"
        anchors.centerIn: Overlay.overlay
        modal: true
        focus: true
        padding: 24
        Material.roundedScale: theme.radius

        background: Rectangle {
            color: theme.background
            border.color: theme.border
            border.width: 1
            radius: theme.radius
        }

        ColumnLayout {
            implicitWidth: 420
            spacing: 12
            LayoutMirroring.enabled: win.rightToLeft
            LayoutMirroring.childrenInherit: true

            Label {
                Layout.fillWidth: true
                text: "Encryption & Recovery Key"
                font.pixelSize: 17
                font.bold: true
                color: theme.foreground
            }

            Label {
                objectName: "recoveryAccountLabel"
                visible: !!(win.snap.user_email)
                Layout.fillWidth: true
                text: "Signed in as " + (win.snap.user_email || "")
                font.pixelSize: 12
                color: theme.textSecondary
                wrapMode: Text.Wrap
            }

            Label {
                Layout.fillWidth: true
                text: "Paste this Recovery Key on your Android phone (or another desktop) to decrypt your synced reminders and history."
                font.pixelSize: 12
                color: theme.textSecondary
                wrapMode: Text.Wrap
            }

            Rectangle {
                Layout.fillWidth: true
                implicitHeight: recoveryKeyValue.implicitHeight + 20
                radius: Math.min(8, theme.radius)
                color: theme.surface
                border.width: 1
                border.color: theme.border

                TextEdit {
                    id: recoveryKeyValue
                    objectName: "recoveryKeyValue"
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 10
                    readOnly: true
                    selectByMouse: true
                    text: win.snap.recovery_key || ""
                    color: theme.foreground
                    font.family: "monospace"
                    font.pixelSize: 13
                    wrapMode: TextEdit.WrapAnywhere
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Item { Layout.fillWidth: true }

                StyledButton {
                    objectName: "closeRecoveryDialogButton"
                    text: "Close"
                    onClicked: recoveryDialog.close()
                }

                StyledButton {
                    objectName: "copyRecoveryKeyButton"
                    primary: true
                    enabled: !!(win.snap.recovery_key)
                    text: "Copy Recovery Key"
                    onClicked: {
                        if (win.snap.recovery_key) {
                            bridge.copyToClipboard(win.snap.recovery_key)
                            bridge.dispatch({ type: "copy_recovery_key" })
                        }
                    }
                }
            }
        }
    }
}
