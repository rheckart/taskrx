import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var add: ({})
    property bool connected: false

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
    }

    Component.onCompleted: syncFields()
    onAddChanged: syncFields()

    Label {
        Layout.fillWidth: true
        text: "Type it the way you'd say it: “Lisinopril 10mg every morning at 8”, “water the plants every Tuesday”."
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
            hint: "What to remember, and when"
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

    ColumnLayout {
        visible: !!(root.add && root.add.has_reading)
        Layout.fillWidth: true
        spacing: 10

        Label {
            objectName: "addWarning"
            visible: !!(root.add && root.add.warning_text)
            Layout.fillWidth: true
            text: root.add ? (root.add.warning_text || "") : ""
            font.pixelSize: 12
            color: theme.warning
            wrapMode: Text.Wrap
        }

        RowLayout {
            spacing: 8

            StyledButton {
                objectName: "kindMedicationButton"
                primary: root.add && root.add.kind === "medication"
                text: "Medication"
                onClicked: bridge.dispatch({
                    type: "set_add_kind",
                    kind: "medication"
                })
            }

            StyledButton {
                objectName: "kindTaskButton"
                primary: root.add && root.add.kind === "task"
                text: "Task"
                onClicked: bridge.dispatch({
                    type: "set_add_kind",
                    kind: "task"
                })
            }
        }

        Label {
            text: "Name"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: nameField
            objectName: "addNameInput"
            Layout.fillWidth: true
            onTextEdited: bridge.dispatch({
                type: "set_add_field",
                field: "name",
                value: text
            })
        }

        ColumnLayout {
            visible: root.add && root.add.kind === "medication"
            Layout.fillWidth: true
            spacing: 4

            Label {
                text: "Dose"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            StyledTextField {
                id: dosageField
                objectName: "addDosageInput"
                Layout.fillWidth: true
                onTextEdited: bridge.dispatch({
                    type: "set_add_field",
                    field: "dosage",
                    value: text
                })
            }
        }

        Label {
            text: "Instructions"
            font.pixelSize: 12
            color: theme.textSecondary
        }

        StyledTextField {
            id: instructionsField
            objectName: "addInstructionsInput"
            Layout.fillWidth: true
            onTextEdited: bridge.dispatch({
                type: "set_add_field",
                field: "instructions",
                value: text
            })
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 4

            Label {
                text: "When"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            Label {
                objectName: "addScheduleText"
                Layout.fillWidth: true
                text: root.add ? (root.add.schedule_text || "") : ""
                font.pixelSize: 14
                color: theme.foreground
                wrapMode: Text.Wrap
            }

            Label {
                Layout.fillWidth: true
                text: "To change when, change the phrase and read it again."
                font.pixelSize: 12
                color: theme.textSecondary
                wrapMode: Text.Wrap
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Item { Layout.fillWidth: true }

            Label {
                visible: !root.connected
                text: "Not connected"
                font.pixelSize: 12
                color: theme.warning
            }

            Label {
                visible: root.connected && !!(root.add && root.add.saving)
                text: (root.add && root.add.waiting_word) ? root.add.waiting_word : "Saving…"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            StyledButton {
                objectName: "saveAddButton"
                visible: root.connected && !(root.add && root.add.saving) && !!(root.add && root.add.can_save)
                primary: true
                text: "Save"
                onClicked: bridge.dispatch({ type: "save_add" })
            }

            Label {
                visible: root.connected && !(root.add && root.add.saving) && !(root.add && root.add.can_save)
                text: (root.add && root.add.cannot_save_hint) ? root.add.cannot_save_hint : "It needs a name and a time it can keep"
                font.pixelSize: 12
                color: theme.textSecondary
            }
        }
    }
}
