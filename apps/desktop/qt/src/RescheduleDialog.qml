import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

Popup {
    id: popup
    objectName: "rescheduleDialog"
    property bool rightToLeft: false
    property string reminderId: ""
    property double scheduledTimeMs: 0
    property string taskName: ""
    property string currentTimeText: ""

    function openFor(row) {
        reminderId = row.reminder_id
        scheduledTimeMs = row.scheduled_time_ms
        taskName = row.name || ""
        currentTimeText = row.time_text || ""
        open()
    }

    anchors.centerIn: Overlay.overlay
    modal: true
    focus: true
    padding: 24
    Material.roundedScale: theme.radius

    onOpened: {
        rescheduleDateField.text = "tomorrow"
        rescheduleTimeField.text = currentTimeText.length > 0 ? currentTimeText : "9:00 AM"
        rescheduleDateField.forceActiveFocus()
    }

    background: Rectangle {
        color: theme.background
        border.color: theme.border
        border.width: 1
        radius: theme.radius
    }

    ColumnLayout {
        implicitWidth: 380
        spacing: 12
        LayoutMirroring.enabled: popup.rightToLeft
        LayoutMirroring.childrenInherit: true

        Label {
            Layout.fillWidth: true
            text: "Reschedule " + popup.taskName
            font.pixelSize: 17
            font.bold: true
            color: theme.foreground
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            text: "Only this occurrence moves. The recurring schedule stays as it is."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        Flow {
            Layout.fillWidth: true
            spacing: 8

            StyledButton {
                compact: true
                text: "In 1 hour"
                onClicked: {
                    bridge.dispatch({
                        type: "reschedule_task",
                        reminder_id: popup.reminderId,
                        scheduled_time_ms: popup.scheduledTimeMs,
                        preset: "in_1h"
                    })
                    popup.close()
                }
            }

            StyledButton {
                compact: true
                text: "Tomorrow"
                onClicked: {
                    bridge.dispatch({
                        type: "reschedule_task",
                        reminder_id: popup.reminderId,
                        scheduled_time_ms: popup.scheduledTimeMs,
                        preset: "tomorrow_same_time"
                    })
                    popup.close()
                }
            }

            StyledButton {
                compact: true
                text: "Next week"
                onClicked: {
                    bridge.dispatch({
                        type: "reschedule_task",
                        reminder_id: popup.reminderId,
                        scheduled_time_ms: popup.scheduledTimeMs,
                        preset: "next_week_same_time"
                    })
                    popup.close()
                }
            }
        }

        Label {
            text: "Day"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: rescheduleDateField
            objectName: "rescheduleDateInput"
            Layout.fillWidth: true
            hint: "today, tomorrow, Friday, or 2026-11-26"
        }

        Label {
            text: "Time"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: rescheduleTimeField
            objectName: "rescheduleTimeInput"
            Layout.fillWidth: true
            hint: "3:00 PM or 15:00"
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Item { Layout.fillWidth: true }

            StyledButton {
                text: "Cancel"
                onClicked: popup.close()
            }

            StyledButton {
                objectName: "confirmRescheduleButton"
                primary: true
                text: "Reschedule"
                enabled: rescheduleDateField.text.trim().length > 0 && rescheduleTimeField.text.trim().length > 0
                onClicked: {
                    bridge.dispatch({
                        type: "reschedule_task",
                        reminder_id: popup.reminderId,
                        scheduled_time_ms: popup.scheduledTimeMs,
                        date: rescheduleDateField.text.trim(),
                        at: rescheduleTimeField.text.trim()
                    })
                    popup.close()
                }
            }
        }
    }
}
