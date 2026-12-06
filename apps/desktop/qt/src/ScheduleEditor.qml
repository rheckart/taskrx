import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var schedule: ({})
    property string kindAction: ""
    property string dayAction: ""
    property string fieldAction: ""
    property string previewObjectName: ""

    spacing: 10

    function syncFields() {
        const s = root.schedule || ({})
        if (timesField.text !== (s.times || ""))
            timesField.text = s.times || ""
        if (daysOfMonthField.text !== (s.days_of_month || ""))
            daysOfMonthField.text = s.days_of_month || ""
        if (everyField.text !== (s.every || ""))
            everyField.text = s.every || ""
        if (dateField.text !== (s.date || ""))
            dateField.text = s.date || ""
        if (atField.text !== (s.at || ""))
            atField.text = s.at || ""
        if (gapField.text !== (s.gap || ""))
            gapField.text = s.gap || ""
        if (limitField.text !== (s.limit || ""))
            limitField.text = s.limit || ""
    }

    Component.onCompleted: syncFields()
    onScheduleChanged: syncFields()
    onVisibleChanged: if (visible) syncFields()

    // Schedule type pills: Daily, Weekly, Monthly, Interval, Once, [No time], [As needed]
    Flow {
        Layout.fillWidth: true
        spacing: 8

        Repeater {
            model: (root.schedule && root.schedule.offered_kinds) ? root.schedule.offered_kinds.length : 0
            delegate: StyledButton {
                required property int index
                readonly property var kindOpt: (root.schedule && root.schedule.offered_kinds && index < root.schedule.offered_kinds.length)
                                               ? root.schedule.offered_kinds[index]
                                               : ({})
                primary: !!(root.schedule && root.schedule.kind === kindOpt.kind)
                compact: true
                text: kindOpt.label || kindOpt.kind || ""
                onClicked: bridge.dispatch({
                    type: root.kindAction,
                    kind: kindOpt.kind
                })
            }
        }
    }

    // Weekly weekday selector
    ColumnLayout {
        visible: !!(root.schedule && root.schedule.kind === "weekly")
        Layout.fillWidth: true
        spacing: 4

        Label {
            text: "Days"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        Flow {
            Layout.fillWidth: true
            spacing: 8

            Repeater {
                model: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
                delegate: StyledButton {
                    required property int index
                    required property string modelData
                    compact: true
                    primary: !!(root.schedule && root.schedule.days_of_week
                                && root.schedule.days_of_week.indexOf(index) !== -1)
                    text: modelData
                    onClicked: bridge.dispatch({
                        type: root.dayAction,
                        day: index
                    })
                }
            }
        }
    }

    // Monthly days
    ColumnLayout {
        visible: !!(root.schedule && root.schedule.kind === "monthly")
        Layout.fillWidth: true
        spacing: 4

        Label {
            text: "Days of the month"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: daysOfMonthField
            objectName: root.objectName ? (root.objectName + "_daysOfMonth") : ""
            Layout.fillWidth: true
            hint: "e.g. 1, 15"
            onTextEdited: bridge.dispatch({
                type: root.fieldAction,
                field: "days_of_month",
                value: text
            })
        }

        Label {
            Layout.fillWidth: true
            text: "A month without that date uses its last day — the 31st fires on February 28."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }
    }

    // Daily / Weekly / Monthly times
    ColumnLayout {
        visible: !!(root.schedule && (
                     root.schedule.kind === "daily"
                     || root.schedule.kind === "weekly"
                     || root.schedule.kind === "monthly"
                 ))
        Layout.fillWidth: true
        spacing: 4

        Label {
            text: "Times"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: timesField
            objectName: root.objectName ? (root.objectName + "_times") : ""
            Layout.fillWidth: true
            hint: "e.g. 9:00 AM or 8:00 AM, 8:00 PM"
            onTextEdited: bridge.dispatch({
                type: root.fieldAction,
                field: "times",
                value: text
            })
        }
    }

    // Interval every + unit
    ColumnLayout {
        visible: !!(root.schedule && root.schedule.kind === "interval")
        Layout.fillWidth: true
        spacing: 6

        Label {
            text: "Repeat every"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: everyField
            objectName: root.objectName ? (root.objectName + "_every") : ""
            Layout.fillWidth: true
            hint: "e.g. 8"
            onTextEdited: bridge.dispatch({
                type: root.fieldAction,
                field: "every",
                value: text
            })
        }

        RowLayout {
            spacing: 8

            Repeater {
                model: (root.schedule && root.schedule.offered_units) ? root.schedule.offered_units.length : 0
                delegate: StyledButton {
                    required property int index
                    readonly property var unitOpt: (root.schedule && root.schedule.offered_units && index < root.schedule.offered_units.length)
                                                   ? root.schedule.offered_units[index]
                                                   : ({})
                    compact: true
                    primary: !!(root.schedule && root.schedule.unit === unitOpt.unit)
                    text: unitOpt.label || unitOpt.unit || ""
                    onClicked: bridge.dispatch({
                        type: root.fieldAction,
                        field: "unit",
                        value: unitOpt.unit
                    })
                }
            }
        }
    }

    // Interval + Once date & time
    ColumnLayout {
        visible: !!(root.schedule && (
                     root.schedule.kind === "interval"
                     || root.schedule.kind === "once"
                 ))
        Layout.fillWidth: true
        spacing: 6

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Label {
                text: (root.schedule && root.schedule.kind === "interval") ? "First on" : "Day"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            Item { Layout.fillWidth: true }

            StyledButton {
                compact: true
                text: "Today"
                primary: !!(root.schedule && (root.schedule.date || "").trim().toLowerCase() === "today")
                onClicked: bridge.dispatch({
                    type: root.fieldAction,
                    field: "date",
                    value: "today"
                })
            }

            StyledButton {
                compact: true
                text: "Tomorrow"
                primary: !!(root.schedule && (root.schedule.date || "").trim().toLowerCase() === "tomorrow")
                onClicked: bridge.dispatch({
                    type: root.fieldAction,
                    field: "date",
                    value: "tomorrow"
                })
            }
        }

        StyledTextField {
            id: dateField
            objectName: root.objectName ? (root.objectName + "_date") : ""
            Layout.fillWidth: true
            hint: "today, tomorrow, Friday, Dec 5, or 2026-12-05"
            onTextEdited: bridge.dispatch({
                type: root.fieldAction,
                field: "date",
                value: text
            })
        }

        Label {
            text: (root.schedule && root.schedule.kind === "interval") ? "At" : "Time"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: atField
            objectName: root.objectName ? (root.objectName + "_at") : ""
            Layout.fillWidth: true
            hint: "e.g. 7:00 PM or 19:00"
            onTextEdited: bridge.dispatch({
                type: root.fieldAction,
                field: "at",
                value: text
            })
        }

        Label {
            visible: !!(root.schedule && root.schedule.kind === "once")
            Layout.fillWidth: true
            text: "This reminds you once, then it is done."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }
    }

    // No time (Backlog)
    Label {
        visible: !!(root.schedule && root.schedule.kind === "none")
        Layout.fillWidth: true
        text: "No set time. This goes to your Backlog, where you can complete it whenever you get to it — or give it a time later."
        font.pixelSize: 12
        color: theme.textSecondary
        wrapMode: Text.Wrap
    }

    // As needed fields
    ColumnLayout {
        visible: !!(root.schedule && root.schedule.kind === "as_needed")
        Layout.fillWidth: true
        spacing: 6

        Label {
            text: "At least this long between doses"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: gapField
            objectName: root.objectName ? (root.objectName + "_gap") : ""
            Layout.fillWidth: true
            hint: "4"
            onTextEdited: bridge.dispatch({
                type: root.fieldAction,
                field: "gap",
                value: text
            })
        }

        RowLayout {
            spacing: 8

            Repeater {
                model: (root.schedule && root.schedule.offered_gap_units) ? root.schedule.offered_gap_units.length : 0
                delegate: StyledButton {
                    required property int index
                    readonly property var gapOpt: (root.schedule && root.schedule.offered_gap_units && index < root.schedule.offered_gap_units.length)
                                                  ? root.schedule.offered_gap_units[index]
                                                  : ({})
                    compact: true
                    primary: !!(root.schedule && root.schedule.gap_unit === gapOpt.unit)
                    text: gapOpt.label || gapOpt.unit || ""
                    onClicked: bridge.dispatch({
                        type: root.fieldAction,
                        field: "gap_unit",
                        value: gapOpt.unit
                    })
                }
            }
        }

        Label {
            text: "No more than this many doses in 24 hours (optional)"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: limitField
            objectName: root.objectName ? (root.objectName + "_limit") : ""
            Layout.fillWidth: true
            hint: "No limit"
            onTextEdited: bridge.dispatch({
                type: root.fieldAction,
                field: "limit",
                value: text
            })
        }

        Label {
            Layout.fillWidth: true
            text: "No times. Take it from Today when you need it; Today says when the next dose is allowed."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }
    }

    // Live schedule reading / validation
    Label {
        objectName: root.previewObjectName
        Layout.fillWidth: true
        text: root.schedule ? (root.schedule.reading_text || "") : ""
        font.pixelSize: 13
        font.bold: !!(root.schedule && root.schedule.reading_valid)
        color: (root.schedule && root.schedule.reading_valid) ? theme.foreground : theme.warning
        wrapMode: Text.Wrap
    }

    Label {
        visible: !!(root.schedule && root.schedule.in_the_past && root.schedule.past_warning)
        Layout.fillWidth: true
        text: root.schedule ? (root.schedule.past_warning || "") : ""
        font.pixelSize: 12
        color: theme.warning
        wrapMode: Text.Wrap
    }
}
