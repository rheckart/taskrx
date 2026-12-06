import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var reminders: ({})
    property bool connected: false

    spacing: 10

    // Kind tabs: Medications | Tasks (matching TodayView)
    RowLayout {
        Layout.fillWidth: true
        spacing: 8

        StyledButton {
            objectName: "remindersTabMedications"
            primary: (root.reminders.tab || "medication") === "medication"
            text: "Medications"
            onClicked: bridge.dispatch({ type: "switch_reminders_tab", tab: "medication" })
        }

        StyledButton {
            objectName: "remindersTabTasks"
            primary: root.reminders.tab === "task"
            text: "Tasks"
            onClicked: bridge.dispatch({ type: "switch_reminders_tab", tab: "task" })
        }

        Item { Layout.fillWidth: true }
    }

    // Schedule filter chips (Tasks defaults to Recurring so one-time tasks stay hidden)
    Flow {
        objectName: "remindersFilters"
        visible: (root.reminders.filters || []).length > 0
        Layout.fillWidth: true
        spacing: 8

        Repeater {
            model: root.reminders.filters || []
            delegate: StyledButton {
                required property var modelData
                objectName: "remindersFilter_" + (modelData.filter || "")
                compact: true
                primary: !!modelData.active
                text: (modelData.count || 0) > 0
                      ? ((modelData.label || "") + " " + modelData.count)
                      : (modelData.label || "")
                onClicked: bridge.dispatch({
                    type: "set_reminders_filter",
                    filter: modelData.filter
                })
            }
        }
    }

    Label {
        objectName: "remindersEmpty"
        visible: (root.reminders.items || []).length === 0
        text: root.reminders.empty_text || "No reminders yet. Add one."
        font.pixelSize: 14
        color: theme.textSecondary
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }

    Repeater {
        model: (root.reminders && root.reminders.items) ? root.reminders.items.length : 0
        delegate: ColumnLayout {
            required property int index
            readonly property var reminderItem: (root.reminders && root.reminders.items && index < root.reminders.items.length)
                                                ? root.reminders.items[index]
                                                : ({})
            Layout.fillWidth: true
            spacing: 8

            CardRow {
                objectName: "reminderCard"
                Layout.fillWidth: true
                highlighted: !!reminderItem.editing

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
                        visible: !!reminderItem.in_flight
                        text: reminderItem.waiting_word || "Saving…"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        visible: !reminderItem.in_flight
                        text: reminderItem.editing ? "Cancel" : "Edit"
                        onClicked: bridge.dispatch({
                            type: "toggle_edit_reminder",
                            reminder_id: reminderItem.id
                        })
                    }

                    Repeater {
                        model: !reminderItem.in_flight ? (reminderItem.actions || []) : []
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

            // Inline editor for this reminder
            CardRow {
                id: reminderEditor
                objectName: (!!reminderItem.editing && !!root.reminders.editing) ? "reminderEditor" : ""
                visible: !!reminderItem.editing && !!root.reminders.editing
                highlighted: true
                Layout.fillWidth: true

                readonly property var edit: (root.reminders && root.reminders.editing) ? root.reminders.editing : ({})
                readonly property bool isTask: edit.kind === "task"

                function syncAll() {
                    const e = root.reminders ? root.reminders.editing : null
                    if (!e)
                        return
                    if (editNameField.text !== (e.name || ""))
                        editNameField.text = e.name || ""
                    if (editDosageField.text !== (e.dosage || ""))
                        editDosageField.text = e.dosage || ""
                    if (editInstructionsField.text !== (e.instructions || ""))
                        editInstructionsField.text = e.instructions || ""
                }

                Component.onCompleted: if (visible) syncAll()
                onVisibleChanged: if (visible) syncAll()

                Connections {
                    target: root
                    function onRemindersChanged() {
                        if (reminderEditor.visible)
                            reminderEditor.syncAll()
                    }
                }

                Label {
                    text: reminderEditor.isTask ? "What do you need to do?" : "Name"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                StyledTextField {
                    id: editNameField
                    objectName: reminderEditor.visible ? "editNameInput" : ""
                    Layout.fillWidth: true
                    hint: reminderEditor.isTask ? "e.g. Call the pharmacy" : "e.g. Metformin"
                    onTextEdited: bridge.dispatch({
                        type: "set_edit_field",
                        field: "name",
                        value: text
                    })
                }

                ColumnLayout {
                    visible: !reminderEditor.isTask
                    Layout.fillWidth: true
                    spacing: 4

                    Label {
                        text: "Dosage (optional)"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledTextField {
                        id: editDosageField
                        objectName: reminderEditor.visible ? "editDosageInput" : ""
                        Layout.fillWidth: true
                        hint: "e.g. 500mg"
                        onTextEdited: bridge.dispatch({
                            type: "set_edit_field",
                            field: "dosage",
                            value: text
                        })
                    }
                }

                Label {
                    text: reminderEditor.isTask ? "Notes (optional)" : "Instructions (optional)"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                StyledTextField {
                    id: editInstructionsField
                    objectName: reminderEditor.visible ? "editInstructionsInput" : ""
                    Layout.fillWidth: true
                    hint: reminderEditor.isTask ? "e.g. ask about the repeat prescription" : "e.g. with food"
                    onTextEdited: bridge.dispatch({
                        type: "set_edit_field",
                        field: "instructions",
                        value: text
                    })
                }

                Label {
                    text: "Schedule"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                ScheduleEditor {
                    objectName: reminderEditor.visible ? "editScheduleEditor" : ""
                    Layout.fillWidth: true
                    schedule: reminderEditor.edit.schedule || ({})
                    kindAction: "set_edit_schedule_kind"
                    dayAction: "toggle_edit_schedule_day"
                    fieldAction: "set_edit_schedule_field"
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8

                    Item { Layout.fillWidth: true }

                    Label {
                        visible: !reminderEditor.edit.can_save && !!(reminderEditor.edit.cannot_save_hint)
                        text: reminderEditor.edit.cannot_save_hint || ""
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        text: "Cancel"
                        onClicked: bridge.dispatch({
                            type: "toggle_edit_reminder",
                            reminder_id: reminderItem.id
                        })
                    }

                    StyledButton {
                        objectName: reminderEditor.visible ? "saveEditReminderButton" : ""
                        visible: !!reminderEditor.edit.can_save
                        primary: true
                        text: "Save changes"
                        onClicked: bridge.dispatch({ type: "save_edit_reminder" })
                    }
                }
            }
        }
    }
}
