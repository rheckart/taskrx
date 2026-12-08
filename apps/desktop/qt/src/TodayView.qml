import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var today: ({})
    property var badges: ({})
    property bool connected: false
    property string customDoseKey: ""

    signal rescheduleRequested(var row)

    spacing: 10

    function isSet(v) {
        return v !== undefined && v !== null
    }

    function toneColor(tone) {
        if (tone === "success")
            return theme.success
        if (tone === "danger")
            return theme.danger
        if (tone === "warning")
            return theme.warning
        return theme.textSecondary
    }

    function openReschedule(row) {
        root.rescheduleRequested(row)
    }

    function rowInSlot(slot, row) {
        if (!slot || !row || !slot.rows)
            return false
        for (let k = 0; k < slot.rows.length; k++) {
            const r = slot.rows[k]
            if (r && r.reminder_id === row.reminder_id && r.scheduled_time_ms === row.scheduled_time_ms)
                return true
        }
        return false
    }

    function batchSlotBeforeRow(idx) {
        const meds = root.today.medications || []
        const slots = root.today.batch_slots || []
        if (idx < 0 || idx >= meds.length || slots.length === 0)
            return null
        const row = meds[idx]
        if (!row || !row.answerable)
            return null
        let matchedSlot = null
        for (let j = 0; j < slots.length; j++) {
            if (rowInSlot(slots[j], row)) {
                matchedSlot = slots[j]
                break
            }
        }
        if (!matchedSlot) {
            for (let j = 0; j < slots.length; j++) {
                const s = slots[j]
                if (s && (!s.rows || s.rows.length === 0) && s.scheduled_time_ms === row.scheduled_time_ms) {
                    matchedSlot = s
                    break
                }
            }
        }
        if (!matchedSlot)
            return null
        const hasExplicitRows = !!(matchedSlot.rows && matchedSlot.rows.length > 0)
        for (let i = 0; i < idx; i++) {
            if (meds[i] && meds[i].answerable) {
                if (hasExplicitRows) {
                    if (rowInSlot(matchedSlot, meds[i]))
                        return null
                } else if (meds[i].scheduled_time_ms === row.scheduled_time_ms) {
                    return null
                }
            }
        }
        return matchedSlot
    }

    function asNeededSummary() {
        const list = root.today.as_needed || []
        const names = []
        for (let i = 0; i < list.length; i++) {
            if (list[i] && list[i].name)
                names.push(list[i].name)
        }
        return names.join(", ")
    }

    // Header: Medications / Tasks tabs, day pager, Show/Hide done
    RowLayout {
        Layout.fillWidth: true
        spacing: 8

        StyledButton {
            objectName: "tabMedications"
            primary: root.today.tab === "medication"
            text: root.badges && root.badges.medications > 0
                  ? ("Medications " + root.badges.medications)
                  : "Medications"
            onClicked: bridge.dispatch({ type: "switch_tab", tab: "medication" })
        }

        StyledButton {
            objectName: "tabTasks"
            primary: root.today.tab === "task"
            text: root.badges && root.badges.tasks > 0
                  ? ("Tasks " + root.badges.tasks)
                  : "Tasks"
            onClicked: bridge.dispatch({ type: "switch_tab", tab: "task" })
        }

        Item {
            visible: root.today.tab === "medication"
            Layout.preferredWidth: 8
        }

        StyledButton {
            objectName: "previousDayButton"
            visible: root.today.tab === "medication"
            text: "‹"
            compact: true
            onClicked: bridge.dispatch({ type: "change_day", delta: -1 })
        }

        Label {
            objectName: "dayHeading"
            visible: root.today.tab === "medication"
            text: root.today.day_heading || "Today"
            font.pixelSize: 18
            font.bold: true
            color: theme.foreground
        }

        StyledButton {
            objectName: "nextDayButton"
            visible: root.today.tab === "medication" && !!root.today.can_go_next_day
            text: "›"
            compact: true
            onClicked: bridge.dispatch({ type: "change_day", delta: 1 })
        }

        Item { Layout.fillWidth: true }

        StyledButton {
            objectName: "hideDoneButton"
            text: root.today.hide_done ? "Show done" : "Hide done"
            onClicked: bridge.dispatch({ type: "toggle_hide_done" })
        }
    }

    // Medications tab: Scheduled at top (with due-soon batch bars inline), rolled-up As needed at bottom
    ColumnLayout {
        visible: root.today.tab === "medication"
        Layout.fillWidth: true
        spacing: 8

        Label {
            objectName: "scheduledHeading"
            visible: root.today.day_offset === 0 && (root.today.as_needed || []).length > 0
            text: "Scheduled"
            font.pixelSize: 12
            font.bold: true
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Label {
            objectName: "medicationsEmpty"
            visible: (root.today.medications || []).length === 0 && !!(root.today.medications_empty_text)
            text: root.today.medications_empty_text || ""
            font.pixelSize: 14
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Repeater {
            model: root.today.medications || []
            delegate: ColumnLayout {
                required property var modelData
                required property int index
                readonly property var medRow: modelData
                readonly property var slotHeader: root.batchSlotBeforeRow(index)
                Layout.fillWidth: true
                spacing: 8

                // Inline batch bar right above the doses due together (only when due or within 1 hour)
                CardRow {
                    visible: !!slotHeader
                    highlighted: true
                    Layout.fillWidth: true
                    objectName: slotHeader ? "batchSlotCard" : ""

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 12

                        Label {
                            Layout.preferredWidth: 64
                            text: slotHeader ? (slotHeader.time_text || "") : ""
                            font.pixelSize: 12
                            color: theme.textSecondary
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Label {
                                Layout.fillWidth: true
                                text: slotHeader ? (slotHeader.title || "") : ""
                                font.pixelSize: 14
                                font.bold: true
                                color: theme.foreground
                                elide: Text.ElideRight
                            }
                            Label {
                                Layout.fillWidth: true
                                text: slotHeader ? (slotHeader.body || "") : ""
                                font.pixelSize: 12
                                color: theme.textSecondary
                                wrapMode: Text.Wrap
                            }
                        }

                        Label {
                            visible: !!(slotHeader && slotHeader.in_flight)
                            text: (slotHeader && slotHeader.waiting_word) ? slotHeader.waiting_word : "Saving…"
                            font.pixelSize: 12
                            color: theme.textSecondary
                        }

                        StyledButton {
                            visible: !!slotHeader && !slotHeader.in_flight
                            primary: true
                            text: "Take all"
                            onClicked: if (slotHeader) {
                                bridge.dispatch({
                                    type: "batch_answer",
                                    scheduled_time_ms: slotHeader.scheduled_time_ms,
                                    batch_group: slotHeader.batch_group || null,
                                    action: "take"
                                })
                            }
                        }

                        StyledButton {
                            visible: !!slotHeader && !slotHeader.in_flight
                            text: "Snooze all"
                            onClicked: if (slotHeader) {
                                bridge.dispatch({
                                    type: "batch_answer",
                                    scheduled_time_ms: slotHeader.scheduled_time_ms,
                                    batch_group: slotHeader.batch_group || null,
                                    action: "snooze"
                                })
                            }
                        }

                        StyledButton {
                            visible: !!slotHeader && !slotHeader.in_flight
                            text: "Skip all"
                            onClicked: if (slotHeader) {
                                bridge.dispatch({
                                    type: "batch_answer",
                                    scheduled_time_ms: slotHeader.scheduled_time_ms,
                                    batch_group: slotHeader.batch_group || null,
                                    action: "skip"
                                })
                            }
                        }
                    }
                }

                CardRow {
                    id: scheduledCard
                    objectName: "scheduledMedCard"
                    highlighted: !!medRow.is_next
                    Layout.fillWidth: true

                    function parsedCustomUnits() {
                        const raw = customDoseInput.text.trim()
                        if (!/^(?:\d+(?:\.\d+)?|\.\d+)$/.test(raw))
                            return NaN
                        const val = Number(raw)
                        return (Number.isFinite(val) && val > 0) ? val : NaN
                    }

                    function submitCustomDose() {
                        const units = scheduledCard.parsedCustomUnits()
                        if (Number.isFinite(units)) {
                            root.customDoseKey = ""
                            bridge.dispatch({
                                type: "answer",
                                reminder_id: medRow.reminder_id,
                                scheduled_time_ms: medRow.scheduled_time_ms,
                                action: "take",
                                units_consumed: units
                            })
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 12

                        Label {
                            Layout.preferredWidth: 64
                            text: medRow.time_text || ""
                            font.pixelSize: 12
                            color: theme.textSecondary
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Label {
                                Layout.fillWidth: true
                                text: medRow.name || ""
                                font.pixelSize: 15
                                font.bold: true
                                color: theme.foreground
                                elide: Text.ElideRight
                            }
                            Label {
                                visible: !!medRow.dosage
                                Layout.fillWidth: true
                                text: medRow.dosage || ""
                                font.pixelSize: 12
                                color: theme.textSecondary
                                elide: Text.ElideRight
                            }
                            Label {
                                objectName: "medDoseText"
                                visible: !!(medRow.dose_text && medRow.dose_text.length > 0)
                                Layout.fillWidth: true
                                text: medRow.dose_text || ""
                                font.pixelSize: 12
                                font.bold: medRow.status === "completed"
                                color: medRow.status === "completed" ? theme.success : theme.accent
                                elide: Text.ElideRight
                            }
                            Label {
                                objectName: "rowTimezoneChip"
                                visible: !!(medRow.timezone_label && medRow.timezone_label.length > 0)
                                Layout.fillWidth: true
                                text: medRow.timezone_label ? ("Fixed TZ: " + medRow.timezone_label) : ""
                                font.pixelSize: 11
                                color: theme.accent
                                elide: Text.ElideRight
                            }
                            Label {
                                objectName: "rowSpacingWait"
                                visible: !!(medRow.spacing_wait_text && medRow.spacing_wait_text.length > 0)
                                Layout.fillWidth: true
                                text: medRow.spacing_wait_text || ""
                                font.pixelSize: 12
                                color: theme.warning
                                wrapMode: Text.Wrap
                            }
                        }

                        Label {
                            visible: !!medRow.is_next
                            text: "NEXT"
                            font.pixelSize: 11
                            font.bold: true
                            color: theme.accent
                        }

                        Label {
                            text: medRow.status_text || ""
                            font.pixelSize: 12
                            color: root.toneColor(medRow.status_tone)
                        }

                        Label {
                            visible: !!medRow.in_flight
                            text: medRow.waiting_word || "Saving…"
                            font.pixelSize: 12
                            color: theme.textSecondary
                        }

                        StyledButton {
                            visible: !medRow.in_flight && !!medRow.answerable
                            primary: true
                            text: medRow.take_label || "Take"
                            onClicked: {
                                if (root.customDoseKey === medRow.key)
                                    root.customDoseKey = ""
                                bridge.dispatch({
                                    type: "answer",
                                    reminder_id: medRow.reminder_id,
                                    scheduled_time_ms: medRow.scheduled_time_ms,
                                    action: "take"
                                })
                            }
                        }

                        StyledButton {
                            visible: !medRow.in_flight && !!medRow.answerable
                            compact: true
                            text: "Dose…"
                            onClicked: {
                                if (root.customDoseKey === medRow.key) {
                                    root.customDoseKey = ""
                                } else {
                                    customDoseInput.text = root.isSet(medRow.dose_units) ? String(medRow.dose_units) : ""
                                    root.customDoseKey = medRow.key
                                }
                            }
                        }

                        StyledButton {
                            visible: !medRow.in_flight && !!medRow.answerable
                            text: "Snooze"
                            onClicked: {
                                if (root.customDoseKey === medRow.key)
                                    root.customDoseKey = ""
                                bridge.dispatch({
                                    type: "answer",
                                    reminder_id: medRow.reminder_id,
                                    scheduled_time_ms: medRow.scheduled_time_ms,
                                    action: "snooze"
                                })
                            }
                        }

                        StyledButton {
                            visible: !medRow.in_flight && !!medRow.answerable
                            text: "Skip"
                            onClicked: {
                                if (root.customDoseKey === medRow.key)
                                    root.customDoseKey = ""
                                bridge.dispatch({
                                    type: "answer",
                                    reminder_id: medRow.reminder_id,
                                    scheduled_time_ms: medRow.scheduled_time_ms,
                                    action: "skip"
                                })
                            }
                        }

                        StyledButton {
                            visible: !medRow.in_flight && !!medRow.undoable
                            text: "Undo"
                            onClicked: bridge.dispatch({
                                type: "answer",
                                reminder_id: medRow.reminder_id,
                                scheduled_time_ms: medRow.scheduled_time_ms,
                                action: "reopen"
                            })
                        }
                    }

                    RowLayout {
                        id: customDoseRow
                        visible: !medRow.in_flight && !!medRow.answerable && root.customDoseKey === medRow.key
                        Layout.fillWidth: true
                        spacing: 8

                        Item { Layout.preferredWidth: 64 }

                        Label {
                            text: "Units taken:"
                            font.pixelSize: 12
                            color: theme.textSecondary
                        }

                        StyledTextField {
                            id: customDoseInput
                            objectName: customDoseRow.visible ? "customDoseInput" : ""
                            Layout.preferredWidth: 96
                            hint: "e.g. 1.5"
                            onAccepted: scheduledCard.submitCustomDose()
                        }

                        StyledButton {
                            objectName: customDoseRow.visible ? "takeCustomDoseButton" : ""
                            primary: true
                            compact: true
                            text: "Log dose"
                            enabled: Number.isFinite(scheduledCard.parsedCustomUnits())
                            onClicked: scheduledCard.submitCustomDose()
                        }

                        StyledButton {
                            compact: true
                            text: "Cancel"
                            onClicked: root.customDoseKey = ""
                        }

                        Item { Layout.fillWidth: true }
                    }
                }
            }
        }

        // Rolled-up As-needed section at the bottom
        Rectangle {
            objectName: "asNeededToggle"
            visible: root.today.day_offset === 0 && (root.today.as_needed || []).length > 0
            Layout.fillWidth: true
            Layout.topMargin: 8
            implicitHeight: asNeededHeaderRow.implicitHeight + 20
            radius: theme.radius
            color: asNeededHeaderMouse.containsMouse ? theme.hover : theme.surface
            border.width: 1
            border.color: theme.border

            MouseArea {
                id: asNeededHeaderMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: bridge.dispatch({ type: "toggle_as_needed" })
            }

            RowLayout {
                id: asNeededHeaderRow
                anchors.fill: parent
                anchors.leftMargin: 12
                anchors.rightMargin: 12
                anchors.topMargin: 10
                anchors.bottomMargin: 10
                spacing: 10

                Label {
                    text: root.today.as_needed_expanded ? "▾" : "▸"
                    font.pixelSize: 13
                    font.bold: true
                    color: theme.textSecondary
                }

                Label {
                    text: "As needed (" + (root.today.as_needed || []).length + ")"
                    font.pixelSize: 13
                    font.bold: true
                    color: theme.foreground
                }

                Label {
                    visible: !root.today.as_needed_expanded
                    Layout.fillWidth: true
                    text: root.asNeededSummary()
                    font.pixelSize: 12
                    color: theme.textSecondary
                    elide: Text.ElideRight
                }

                Item {
                    visible: !!root.today.as_needed_expanded
                    Layout.fillWidth: true
                }

                StyledButton {
                    objectName: "asNeededToggleButton"
                    compact: true
                    text: root.today.as_needed_expanded ? "Hide" : "Show"
                    onClicked: bridge.dispatch({ type: "toggle_as_needed" })
                }
            }
        }

        Repeater {
            model: (root.today.day_offset === 0 && !!root.today.as_needed_expanded) ? (root.today.as_needed || []) : []
            delegate: CardRow {
                required property var modelData
                objectName: "asNeededCard"
                Layout.fillWidth: true

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Label {
                            Layout.fillWidth: true
                            text: modelData.name
                            font.pixelSize: 15
                            font.bold: true
                            color: theme.foreground
                            elide: Text.ElideRight
                        }
                        Label {
                            visible: !!modelData.dosage
                            Layout.fillWidth: true
                            text: modelData.dosage || ""
                            font.pixelSize: 12
                            color: theme.textSecondary
                            elide: Text.ElideRight
                        }
                    }

                    Label {
                        text: modelData.status_text || ""
                        font.pixelSize: 12
                        color: modelData.ready ? theme.success : theme.textSecondary
                    }

                    Label {
                        visible: !!modelData.in_flight
                        text: modelData.waiting_word || "Saving…"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        visible: !modelData.in_flight && !root.isSet(modelData.recently_recorded_at_ms)
                        primary: !!modelData.ready
                        text: modelData.take_label || "Take now"
                        onClicked: bridge.dispatch({
                            type: "take_as_needed",
                            reminder_id: modelData.reminder_id
                        })
                    }

                    StyledButton {
                        visible: !modelData.in_flight && root.isSet(modelData.recently_recorded_at_ms)
                        primary: !!modelData.confirm_again
                        text: modelData.confirm_again ? "Take again?" : "Take again"
                        onClicked: bridge.dispatch({
                            type: "take_as_needed",
                            reminder_id: modelData.reminder_id
                        })
                    }

                    StyledButton {
                        visible: !modelData.in_flight && root.isSet(modelData.recently_recorded_at_ms) && !!modelData.can_undo_recent
                        text: "Undo"
                        onClicked: bridge.dispatch({
                            type: "undo_recent",
                            reminder_id: modelData.reminder_id,
                            source: "as_needed"
                        })
                    }

                    Label {
                        visible: !modelData.in_flight && root.isSet(modelData.recently_recorded_at_ms)
                        text: modelData.recently_recorded_text || ""
                        font.pixelSize: 12
                        color: theme.success
                    }
                }
            }
        }
    }

    // Tasks tab
    ColumnLayout {
        visible: root.today.tab === "task"
        Layout.fillWidth: true
        spacing: 8

        Label {
            objectName: "tasksEmpty"
            visible: !!(root.today.tasks_empty_text)
                     && (root.today.overdue || []).length === 0
                     && (root.today.due_today || []).length === 0
                     && (root.today.upcoming || []).length === 0
            text: root.today.tasks_empty_text || ""
            font.pixelSize: 14
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        // Overdue
        Label {
            visible: (root.today.overdue || []).length > 0
            text: "Overdue"
            font.pixelSize: 12
            font.bold: true
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Repeater {
            model: root.today.overdue || []
            delegate: taskRowDelegate
        }

        // Due today
        Label {
            visible: (root.today.due_today || []).length > 0
            text: "Due today"
            font.pixelSize: 12
            font.bold: true
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Repeater {
            model: root.today.due_today || []
            delegate: taskRowDelegate
        }

        // Upcoming days
        Repeater {
            model: root.today.upcoming || []
            delegate: ColumnLayout {
                required property var modelData
                Layout.fillWidth: true
                spacing: 8

                Label {
                    text: modelData.day_text || ""
                    font.pixelSize: 12
                    font.bold: true
                    color: theme.textSecondary
                    Layout.topMargin: 4
                }

                Repeater {
                    model: modelData.rows || []
                    delegate: taskRowDelegate
                }
            }
        }
    }

    Component {
        id: taskRowDelegate

        CardRow {
            required property var modelData
            highlighted: !!modelData.is_next
            Layout.fillWidth: true

            RowLayout {
                Layout.fillWidth: true
                spacing: 12

                Label {
                    Layout.preferredWidth: 64
                    text: modelData.time_text || ""
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Label {
                        Layout.fillWidth: true
                        text: modelData.name || ""
                        font.pixelSize: 15
                        font.bold: true
                        color: theme.foreground
                        elide: Text.ElideRight
                    }
                    Label {
                        visible: !!modelData.dosage
                        Layout.fillWidth: true
                        text: modelData.dosage || ""
                        font.pixelSize: 12
                        color: theme.textSecondary
                        elide: Text.ElideRight
                    }
                    Label {
                        objectName: "rowTimezoneChip"
                        visible: !!(modelData.timezone_label && modelData.timezone_label.length > 0)
                        Layout.fillWidth: true
                        text: modelData.timezone_label ? ("Fixed TZ: " + modelData.timezone_label) : ""
                        font.pixelSize: 11
                        color: theme.accent
                        elide: Text.ElideRight
                    }
                    Label {
                        objectName: "rowSpacingWait"
                        visible: !!(modelData.spacing_wait_text && modelData.spacing_wait_text.length > 0)
                        Layout.fillWidth: true
                        text: modelData.spacing_wait_text || ""
                        font.pixelSize: 12
                        color: theme.warning
                        wrapMode: Text.Wrap
                    }
                }

                Label {
                    text: modelData.status_text || ""
                    font.pixelSize: 12
                    color: root.toneColor(modelData.status_tone)
                }

                Label {
                    visible: !!modelData.in_flight
                    text: modelData.waiting_word || "Saving…"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                StyledButton {
                    visible: !modelData.in_flight && !!modelData.answerable
                    primary: true
                    text: modelData.take_label || "Done"
                    onClicked: bridge.dispatch({
                        type: "answer",
                        reminder_id: modelData.reminder_id,
                        scheduled_time_ms: modelData.scheduled_time_ms,
                        action: "take"
                    })
                }

                StyledButton {
                    visible: !modelData.in_flight && !!modelData.answerable
                    text: "Snooze"
                    onClicked: bridge.dispatch({
                        type: "answer",
                        reminder_id: modelData.reminder_id,
                        scheduled_time_ms: modelData.scheduled_time_ms,
                        action: "snooze"
                    })
                }

                StyledButton {
                    visible: !modelData.in_flight && !!modelData.answerable
                    text: "Skip"
                    onClicked: bridge.dispatch({
                        type: "answer",
                        reminder_id: modelData.reminder_id,
                        scheduled_time_ms: modelData.scheduled_time_ms,
                        action: "skip"
                    })
                }

                StyledButton {
                    visible: !modelData.in_flight && !!modelData.can_reschedule
                    text: "Reschedule"
                    onClicked: root.openReschedule(modelData)
                }

                StyledButton {
                    visible: !modelData.in_flight && !!modelData.undoable
                    text: "Undo"
                    onClicked: bridge.dispatch({
                        type: "answer",
                        reminder_id: modelData.reminder_id,
                        scheduled_time_ms: modelData.scheduled_time_ms,
                        action: "reopen"
                    })
                }
            }
        }
    }
}
