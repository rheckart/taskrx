import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var reminders: ({})
    property var spacingRules: ({})
    property var plans: ({})
    property bool multiProfile: false
    property bool connected: false

    readonly property var supplyCheck: (root.reminders && root.reminders.supply_check)
                                       ? root.reminders.supply_check
                                       : ({})

    spacing: 10

    function toneColor(tone) {
        if (tone === "success")
            return theme.success
        if (tone === "danger")
            return theme.danger
        return theme.textSecondary
    }

    function syncSupplyDays() {
        const sc = (root.reminders && root.reminders.supply_check) ? root.reminders.supply_check : ({})
        const target = sc.days_text || ""
        if (supplyDaysField.text !== target)
            supplyDaysField.text = target
    }

    Component.onCompleted: syncSupplyDays()
    onSupplyCheckChanged: syncSupplyDays()
    onRemindersChanged: syncSupplyDays()

    // Kind tabs: Medications | Tasks (matching TodayView) + Supply check toggle on Medications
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

        StyledButton {
            objectName: "spacingRulesButton"
            compact: true
            primary: !!(root.spacingRules && root.spacingRules.open)
            text: (root.spacingRules && (root.spacingRules.active_count || 0) > 0)
                  ? ("Spacing rules " + root.spacingRules.active_count)
                  : "Spacing rules"
            onClicked: bridge.dispatch({ type: "toggle_spacing_rules_panel", open: true })
        }

        StyledButton {
            objectName: "plansButton"
            compact: true
            primary: !!(root.plans && root.plans.open)
            text: (root.plans && (root.plans.pending_proposals_count || 0) > 0)
                  ? ("Plans " + root.plans.pending_proposals_count)
                  : "Plans"
            onClicked: bridge.dispatch({ type: "toggle_plans_panel", open: true })
        }

        StyledButton {
            objectName: "supplyCheckToggleButton"
            visible: (root.reminders.tab || "medication") === "medication"
            primary: !!root.supplyCheck.open
            text: "Supply check"
            onClicked: bridge.dispatch({ type: "toggle_supply_check" })
        }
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

    // Collapsible Supply / Travel Packing Check panel on Medications tab
    CardRow {
        id: supplyCheckPanel
        objectName: "supplyCheckPanel"
        visible: (root.reminders.tab || "medication") === "medication" && !!root.supplyCheck.open
        highlighted: true
        Layout.fillWidth: true

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Label {
                text: "Supply check"
                font.pixelSize: 14
                font.bold: true
                color: theme.foreground
            }

            Item { Layout.fillWidth: true }

            StyledButton {
                objectName: "supplyPreset7d"
                compact: true
                primary: root.supplyCheck.days === 7
                text: "7d"
                onClicked: bridge.dispatch({ type: "set_supply_check_days", days: "7" })
            }

            StyledButton {
                objectName: "supplyPreset14d"
                compact: true
                primary: root.supplyCheck.days === 14
                text: "14d"
                onClicked: bridge.dispatch({ type: "set_supply_check_days", days: "14" })
            }

            StyledButton {
                objectName: "supplyPreset30d"
                compact: true
                primary: root.supplyCheck.days === 30
                text: "30d"
                onClicked: bridge.dispatch({ type: "set_supply_check_days", days: "30" })
            }

            Label {
                text: "Days"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            StyledTextField {
                id: supplyDaysField
                objectName: "supplyCheckDaysInput"
                Layout.preferredWidth: 72
                hint: "7"
                onTextEdited: bridge.dispatch({
                    type: "set_supply_check_days",
                    days: text
                })
            }
        }

        Label {
            objectName: "supplyCheckError"
            visible: !!(root.supplyCheck.error_text && root.supplyCheck.error_text.length > 0)
            Layout.fillWidth: true
            text: root.supplyCheck.error_text || ""
            font.pixelSize: 12
            color: theme.warning
            wrapMode: Text.Wrap
        }

        Label {
            objectName: "supplyCheckEmpty"
            visible: !!root.supplyCheck.days_valid
                     && (root.supplyCheck.items || []).length === 0
                     && !!(root.supplyCheck.empty_text)
            Layout.fillWidth: true
            text: root.supplyCheck.empty_text || ""
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        Repeater {
            model: (root.supplyCheck && root.supplyCheck.items) ? root.supplyCheck.items.length : 0
            delegate: Rectangle {
                required property int index
                readonly property var need: (root.supplyCheck && root.supplyCheck.items && index < root.supplyCheck.items.length)
                                            ? root.supplyCheck.items[index]
                                            : ({})
                objectName: "supplyCheckItem"
                Layout.fillWidth: true
                implicitHeight: needRow.implicitHeight + 14
                radius: Math.min(8, theme.radius)
                color: theme.background
                border.width: 1
                border.color: theme.border

                RowLayout {
                    id: needRow
                    anchors.fill: parent
                    anchors.leftMargin: 10
                    anchors.rightMargin: 10
                    anchors.topMargin: 7
                    anchors.bottomMargin: 7
                    spacing: 10

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        Label {
                            Layout.fillWidth: true
                            text: need.dosage ? ((need.name || "") + " · " + need.dosage) : (need.name || "")
                            font.pixelSize: 13
                            font.bold: true
                            color: theme.foreground
                            elide: Text.ElideRight
                        }

                        Label {
                            Layout.fillWidth: true
                            text: (need.occurrences_text || "") + " · " + (need.units_needed_text || "") + " · " + (need.on_hand_text || "")
                            font.pixelSize: 12
                            color: theme.textSecondary
                            elide: Text.ElideRight
                        }
                    }

                    Label {
                        objectName: "supplyCheckBadge"
                        text: need.status_text || ""
                        font.pixelSize: 12
                        font.bold: true
                        color: root.toneColor(need.status_tone)
                    }
                }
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
                highlighted: !!reminderItem.editing || !!reminderItem.is_appointment

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            Label {
                                text: reminderItem.title || reminderItem.name || ""
                                font.pixelSize: 15
                                font.bold: true
                                color: theme.foreground
                                elide: Text.ElideRight
                                Layout.fillWidth: !reminderItem.is_appointment
                                Layout.maximumWidth: 340
                            }

                            Rectangle {
                                objectName: "appointmentBadge"
                                visible: !!reminderItem.is_appointment
                                radius: Math.min(6, theme.radius)
                                color: theme.accent
                                implicitWidth: apptBadgeLabel.implicitWidth + 10
                                implicitHeight: apptBadgeLabel.implicitHeight + 4

                                Label {
                                    id: apptBadgeLabel
                                    anchors.centerIn: parent
                                    text: "Appointment"
                                    font.pixelSize: 11
                                    font.bold: true
                                    color: theme.accentForeground
                                }
                            }

                            Item {
                                visible: !!reminderItem.is_appointment
                                Layout.fillWidth: true
                            }
                        }

                        Label {
                            Layout.fillWidth: true
                            text: reminderItem.schedule_text || ""
                            font.pixelSize: 12
                            color: theme.textSecondary
                            elide: Text.ElideRight
                        }

                        Label {
                            objectName: "reminderTimezoneChip"
                            visible: !!(reminderItem.timezone_label && reminderItem.timezone_label.length > 0)
                            Layout.fillWidth: true
                            text: reminderItem.timezone_label ? ("Fixed TZ: " + reminderItem.timezone_label) : ""
                            font.pixelSize: 11
                            color: theme.accent
                            elide: Text.ElideRight
                        }
                    }

                    Label {
                        objectName: "reminderPhaseLabel"
                        visible: !!(reminderItem.phase_text && reminderItem.phase_text.length > 0)
                        text: reminderItem.phase_text || ""
                        font.pixelSize: 12
                        font.bold: reminderItem.phase === "course_completed"
                        color: reminderItem.phase === "paused"
                               ? theme.warning
                               : (reminderItem.phase === "course_completed"
                                  ? theme.success
                                  : (reminderItem.phase === "stopped" ? theme.danger : theme.textSecondary))
                    }

                    Label {
                        visible: !!reminderItem.in_flight
                        text: reminderItem.waiting_word || "Saving…"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        objectName: "saveAsTemplateButton_" + (reminderItem.id || "")
                        compact: true
                        visible: !reminderItem.in_flight
                        text: "Save as template"
                        onClicked: bridge.dispatch({
                            type: "save_reminder_as_template",
                            reminder_id: reminderItem.id
                        })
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
                    if (editTzZoneField.text !== (e.timezone_zone_id || ""))
                        editTzZoneField.text = e.timezone_zone_id || ""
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
                    objectName: reminderEditor.visible ? "editProfileLabel" : ""
                    visible: root.multiProfile && !!(reminderEditor.edit.profile_name)
                    Layout.fillWidth: true
                    text: "Profile: " + (reminderEditor.edit.profile_name || "")
                    font.pixelSize: 12
                    color: theme.textSecondary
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

                RowLayout {
                    visible: reminderEditor.isTask
                    Layout.fillWidth: true
                    spacing: 8

                    StyledButton {
                        objectName: reminderEditor.visible ? "editAppointmentToggle" : ""
                        compact: true
                        primary: !!reminderEditor.edit.is_appointment
                        text: reminderEditor.edit.is_appointment ? "Appointment ✓" : "Mark as appointment"
                        onClicked: bridge.dispatch({
                            type: "set_edit_appointment",
                            enabled: !reminderEditor.edit.is_appointment
                        })
                    }

                    Label {
                        visible: !!reminderEditor.edit.is_appointment
                        Layout.fillWidth: true
                        text: "Tagged “appointment” — shown under Tasks → Appointments."
                        font.pixelSize: 11
                        color: theme.accent
                        elide: Text.ElideRight
                    }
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
                    targetScope: "edit"
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 6

                    Label {
                        text: "Timezone"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    RowLayout {
                        spacing: 8

                        StyledButton {
                            objectName: reminderEditor.visible ? "editTzLocalButton" : ""
                            compact: true
                            primary: (reminderEditor.edit.timezone_policy || "follow_local_clock") === "follow_local_clock"
                            text: "Follow local clock"
                            onClicked: bridge.dispatch({
                                type: "set_edit_timezone_policy",
                                mode: "follow_local_clock"
                            })
                        }

                        StyledButton {
                            objectName: reminderEditor.visible ? "editTzFixedButton" : ""
                            compact: true
                            primary: reminderEditor.edit.timezone_policy === "fixed_zone"
                            text: "Fixed timezone"
                            onClicked: bridge.dispatch({
                                type: "set_edit_timezone_policy",
                                mode: "fixed_zone"
                            })
                        }
                    }

                    StyledTextField {
                        id: editTzZoneField
                        objectName: reminderEditor.visible ? "editTzZoneInput" : ""
                        visible: reminderEditor.edit.timezone_policy === "fixed_zone"
                        Layout.fillWidth: true
                        hint: "e.g. America/New_York, Europe/London, UTC"
                        onTextEdited: bridge.dispatch({
                            type: "set_edit_timezone_policy",
                            mode: "fixed_zone",
                            zone_id: text
                        })
                    }

                    Label {
                        visible: reminderEditor.edit.timezone_policy === "fixed_zone" && !reminderEditor.edit.timezone_valid
                        Layout.fillWidth: true
                        text: "Enter a valid IANA timezone, like America/New_York."
                        font.pixelSize: 12
                        color: theme.warning
                        wrapMode: Text.Wrap
                    }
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
