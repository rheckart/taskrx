import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var add: ({})
    property var profiles: ({})
    property bool connected: false

    readonly property bool isTask: !!(root.add && root.add.kind === "task")

    spacing: 12

    function syncFields() {
        const a = root.add || ({})
        if (phraseField.text !== (a.phrase || ""))
            phraseField.text = a.phrase || ""
        if (nameField.text !== (a.name || ""))
            nameField.text = a.name || ""
        if (dosageField.text !== (a.dosage || ""))
            dosageField.text = a.dosage || ""
        if (instructionsField.text !== (a.instructions || ""))
            instructionsField.text = a.instructions || ""
        if (tzZoneField.text !== (a.timezone_zone_id || ""))
            tzZoneField.text = a.timezone_zone_id || ""
    }

    Component.onCompleted: syncFields()
    onAddChanged: syncFields()

    // Optional quick-fill phrase bar
    CardRow {
        Layout.fillWidth: true

        Label {
            Layout.fillWidth: true
            text: "Quick fill (optional) — type it the way you'd say it, or fill in the form below."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            StyledTextField {
                id: phraseField
                objectName: "phraseInput"
                Layout.fillWidth: true
                hint: "e.g. “Lisinopril 10mg every morning at 8”, “water the plants every Tuesday”"
                onTextEdited: bridge.dispatch({
                    type: "parse_phrase",
                    phrase: text
                })
                onAccepted: bridge.dispatch({
                    type: "parse_phrase",
                    phrase: text
                })
            }

            StyledButton {
                objectName: "readPhraseButton"
                primary: true
                text: "Read it"
                onClicked: bridge.dispatch({
                    type: "parse_phrase",
                    phrase: phraseField.text
                })
            }
        }

        Label {
            objectName: "addWarning"
            visible: !!(root.add && root.add.warning_text)
            Layout.fillWidth: true
            text: root.add ? (root.add.warning_text || "") : ""
            font.pixelSize: 12
            color: theme.warning
            wrapMode: Text.Wrap
        }
    }

    // Always-visible manual form & schedule editor
    CardRow {
        Layout.fillWidth: true

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 10

            ColumnLayout {
                objectName: "addProfileSelector"
                visible: !!(root.profiles && root.profiles.multi_profile)
                Layout.fillWidth: true
                spacing: 4

                Label {
                    text: "Profile"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: 6

                    Repeater {
                        model: (root.profiles && root.profiles.items) ? root.profiles.items.length : 0
                        delegate: StyledButton {
                            required property int index
                            readonly property var profileItem: (root.profiles && root.profiles.items && index < root.profiles.items.length)
                                                               ? root.profiles.items[index]
                                                               : ({})
                            objectName: "addProfileOption_" + (profileItem.id || "")
                            compact: true
                            primary: (root.add && root.add.profile_id ? root.add.profile_id : "self") === profileItem.id
                            text: profileItem.name || ""
                            onClicked: bridge.dispatch({
                                type: "set_add_profile",
                                profile_id: profileItem.id
                            })
                        }
                    }
                }
            }

            RowLayout {
                spacing: 8

                StyledButton {
                    objectName: "kindMedicationButton"
                    primary: !root.isTask
                    text: "Medication"
                    onClicked: bridge.dispatch({
                        type: "set_add_kind",
                        kind: "medication"
                    })
                }

                StyledButton {
                    objectName: "kindTaskButton"
                    primary: root.isTask
                    text: "Task"
                    onClicked: bridge.dispatch({
                        type: "set_add_kind",
                        kind: "task"
                    })
                }
            }

            Label {
                text: root.isTask ? "What do you need to do?" : "Name"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            StyledTextField {
                id: nameField
                objectName: "addNameInput"
                Layout.fillWidth: true
                hint: root.isTask ? "e.g. Call the pharmacy" : "e.g. Metformin"
                onTextEdited: bridge.dispatch({
                    type: "set_add_field",
                    field: "name",
                    value: text
                })
            }

            ColumnLayout {
                visible: !root.isTask
                Layout.fillWidth: true
                spacing: 4

                Label {
                    text: "Dosage (optional)"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                StyledTextField {
                    id: dosageField
                    objectName: "addDosageInput"
                    Layout.fillWidth: true
                    hint: "e.g. 500mg"
                    onTextEdited: bridge.dispatch({
                        type: "set_add_field",
                        field: "dosage",
                        value: text
                    })
                }
            }

            Label {
                text: root.isTask ? "Notes (optional)" : "Instructions (optional)"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            StyledTextField {
                id: instructionsField
                objectName: "addInstructionsInput"
                Layout.fillWidth: true
                hint: root.isTask ? "e.g. ask about the repeat prescription" : "e.g. with food"
                onTextEdited: bridge.dispatch({
                    type: "set_add_field",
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
                id: addScheduleEditor
                objectName: "addScheduleEditor"
                Layout.fillWidth: true
                schedule: root.add ? (root.add.schedule || ({})) : ({})
                kindAction: "set_add_schedule_kind"
                dayAction: "toggle_add_schedule_day"
                fieldAction: "set_add_schedule_field"
                targetScope: "add"
                previewObjectName: "addScheduleText"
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
                        objectName: "addTzLocalButton"
                        compact: true
                        primary: (root.add && root.add.timezone_policy ? root.add.timezone_policy : "follow_local_clock") === "follow_local_clock"
                        text: "Follow local clock"
                        onClicked: bridge.dispatch({
                            type: "set_add_timezone_policy",
                            mode: "follow_local_clock"
                        })
                    }

                    StyledButton {
                        objectName: "addTzFixedButton"
                        compact: true
                        primary: !!(root.add && root.add.timezone_policy === "fixed_zone")
                        text: "Fixed timezone"
                        onClicked: bridge.dispatch({
                            type: "set_add_timezone_policy",
                            mode: "fixed_zone"
                        })
                    }
                }

                StyledTextField {
                    id: tzZoneField
                    objectName: "addTzZoneInput"
                    visible: !!(root.add && root.add.timezone_policy === "fixed_zone")
                    Layout.fillWidth: true
                    hint: "e.g. America/New_York, Europe/London, UTC"
                    onTextEdited: bridge.dispatch({
                        type: "set_add_timezone_policy",
                        mode: "fixed_zone",
                        zone_id: text
                    })
                }

                Label {
                    objectName: "addTzError"
                    visible: !!(root.add && root.add.timezone_policy === "fixed_zone" && !root.add.timezone_valid)
                    Layout.fillWidth: true
                    text: "Enter a valid IANA timezone, like America/New_York."
                    font.pixelSize: 12
                    color: theme.warning
                    wrapMode: Text.Wrap
                }
            }

            Label {
                visible: root.isTask
                Layout.fillWidth: true
                text: "Tasks show up on your timeline. They don’t sound an alarm the way a medication does."
                font.pixelSize: 12
                color: theme.textSecondary
                wrapMode: Text.Wrap
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Item { Layout.fillWidth: true }

                Label {
                    visible: !!(root.add && root.add.saving)
                    text: (root.add && root.add.waiting_word) ? root.add.waiting_word : "Saving…"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                Label {
                    visible: !(root.add && root.add.saving) && !(root.add && root.add.can_save)
                    text: (root.add && root.add.cannot_save_hint) ? root.add.cannot_save_hint : "It needs a name and a time it can keep"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                StyledButton {
                    objectName: "saveAddButton"
                    visible: !(root.add && root.add.saving) && !!(root.add && root.add.can_save)
                    primary: true
                    text: root.isTask ? "Save task" : "Save medication"
                    onClicked: bridge.dispatch({ type: "save_add" })
                }
            }
        }
    }
}
