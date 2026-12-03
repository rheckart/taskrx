import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var reminders: ({})
    property bool connected: false

    spacing: 10

    Label {
        objectName: "remindersEmpty"
        visible: (root.reminders.items || []).length === 0
        text: root.reminders.empty_text || "No reminders yet. Add one."
        font.pixelSize: 14
        color: theme.textSecondary
    }

    Repeater {
        model: root.reminders.items || []
        delegate: CardRow {
            required property var modelData
            readonly property var reminderItem: modelData
            Layout.fillWidth: true

            RowLayout {
                Layout.fillWidth: true
                spacing: 12

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2

                    Label {
                        Layout.fillWidth: true
                        text: reminderItem.title || reminderItem.name || ""
                        font.pixelSize: 15
                        font.bold: true
                        color: theme.foreground
                        elide: Text.ElideRight
                    }

                    Label {
                        Layout.fillWidth: true
                        text: reminderItem.schedule_text || ""
                        font.pixelSize: 12
                        color: theme.textSecondary
                        elide: Text.ElideRight
                    }
                }

                Label {
                    visible: !!(reminderItem.phase_text && reminderItem.phase_text.length > 0)
                    text: reminderItem.phase_text || ""
                    font.pixelSize: 12
                    color: reminderItem.phase === "paused"
                           ? theme.warning
                           : (reminderItem.phase === "stopped" ? theme.danger : theme.textSecondary)
                }

                Label {
                    visible: root.connected && !!reminderItem.in_flight
                    text: reminderItem.waiting_word || "Saving…"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                Repeater {
                    model: (root.connected && !reminderItem.in_flight) ? (reminderItem.actions || []) : []
                    delegate: StyledButton {
                        required property var modelData
                        primary: !!modelData.confirming
                        text: modelData.label || modelData.action
                        onClicked: bridge.dispatch({
                            type: modelData.action,
                            reminder_id: reminderItem.id
                        })
                    }
                }
            }
        }
    }
}
