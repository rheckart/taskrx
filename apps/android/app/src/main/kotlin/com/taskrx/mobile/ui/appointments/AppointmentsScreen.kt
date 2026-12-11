package com.taskrx.mobile.ui.appointments

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.mobile.appointments.DoctorContact
import com.taskrx.mobile.appointments.buildDialIntent
import com.taskrx.mobile.appointments.buildMapIntent
import com.taskrx.mobile.format.describeSchedule
import com.taskrx.mobile.format.formatFullDayTime
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.ListScaffold
import com.taskrx.mobile.ui.components.PrimaryButton
import com.taskrx.mobile.ui.components.SectionHeader
import com.taskrx.mobile.ui.forms.SchedulePicker

data class AppointmentsActions(
    val onRefresh: () -> Unit,
    val onStartAddAppointment: () -> Unit = {},
    val onCancelAddAppointment: () -> Unit = {},
    val onAppointmentTitle: (String) -> Unit = {},
    val onAppointmentAt: (Long) -> Unit = {},
    val onAppointmentDoctorName: (String) -> Unit = {},
    val onAppointmentClinic: (String) -> Unit = {},
    val onAppointmentPhone: (String) -> Unit = {},
    val onAppointmentAddress: (String) -> Unit = {},
    val onAppointmentNotes: (String) -> Unit = {},
    val onPickDoctorForAppointment: (DoctorContact) -> Unit = {},
    val onSaveAppointment: () -> Unit = {},
    val onEditReminder: (String) -> Unit = {},
    val onStartAddDoctor: () -> Unit = {},
    val onStartEditDoctor: (DoctorContact) -> Unit = {},
    val onCancelDoctorForm: () -> Unit = {},
    val onDoctorName: (String) -> Unit = {},
    val onDoctorClinic: (String) -> Unit = {},
    val onDoctorPhone: (String) -> Unit = {},
    val onDoctorAddress: (String) -> Unit = {},
    val onSaveDoctor: () -> Unit = {},
    val onDeleteDoctor: (String) -> Unit = {},
    val onOpenIntentError: (String) -> Unit = {},
)

@Composable
fun AppointmentsContent(
    state: AppointmentsState,
    actions: AppointmentsActions,
    modifier: Modifier = Modifier,
    now: () -> Long = System::currentTimeMillis,
    onLaunchDial: ((Intent) -> Unit)? = null,
    onLaunchMap: ((Intent) -> Unit)? = null,
) {
    val context = LocalContext.current
    val dial: (String) -> Unit = { phone ->
        buildDialIntent(phone)?.let { intent ->
            if (onLaunchDial != null) {
                onLaunchDial(intent)
            } else {
                launchExternal(context, intent) { actions.onOpenIntentError("No phone app found on this device.") }
            }
        }
    }
    val openMap: (String) -> Unit = { address ->
        buildMapIntent(address)?.let { intent ->
            if (onLaunchMap != null) {
                onLaunchMap(intent)
            } else {
                launchExternal(context, intent) { actions.onOpenIntentError("No maps app found on this device.") }
            }
        }
    }

    ListScaffold(
        loading = state.loading,
        error = state.error,
        refreshing = state.refreshing,
        onRefresh = actions.onRefresh,
        skeletonRows = 4,
        loadingDescription = "Loading appointments",
        modifier = modifier,
    ) {
        item(key = "hdr-appointments") {
            SectionHeader("Appointments")
        }

        item(key = "add-appointment-slot") {
            if (state.addingAppointment) {
                AddAppointmentForm(state, actions, now)
            } else {
                Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)) {
                    TextButton(onClick = actions.onStartAddAppointment) {
                        Text("+ Add appointment")
                    }
                }
            }
            HorizontalDivider(color = TaskRxColors.Divider)
        }

        if (state.appointments.isEmpty() && !state.addingAppointment) {
            item(key = "empty-appointments") {
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 16.dp)) {
                    Text("No appointments yet", fontWeight = FontWeight.SemiBold)
                    HintText("Appointments are saved as task reminders tagged “appointment” so they show on your timeline.")
                }
                HorizontalDivider(color = TaskRxColors.Divider)
            }
        } else {
            items(state.appointments, key = { "appt-${it.reminder.id}" }) { row ->
                AppointmentItem(
                    row = row,
                    onEdit = { actions.onEditReminder(row.reminder.id) },
                    onDial = dial,
                    onMap = openMap,
                )
                HorizontalDivider(color = TaskRxColors.Divider)
            }
        }

        item(key = "hdr-doctors") {
            SectionHeader("Doctors", Modifier.padding(top = 12.dp))
        }

        item(key = "add-doctor-slot") {
            if (state.doctorFormOpen) {
                DoctorForm(state, actions)
            } else {
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
                    HintText("Stored only on this phone for quick calling and directions. Never synced.")
                    TextButton(onClick = actions.onStartAddDoctor) {
                        Text("+ Add doctor")
                    }
                }
            }
            HorizontalDivider(color = TaskRxColors.Divider)
        }

        if (state.doctors.isEmpty() && !state.doctorFormOpen) {
            item(key = "empty-doctors") {
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 16.dp)) {
                    Text("No doctors saved yet", fontWeight = FontWeight.SemiBold)
                    HintText("Add a doctor or clinic to call or open directions in one tap.")
                }
            }
        } else {
            items(state.doctors, key = { "doc-${it.id}" }) { contact ->
                DoctorItem(
                    contact = contact,
                    onDial = dial,
                    onMap = openMap,
                    onEdit = { actions.onStartEditDoctor(contact) },
                    onDelete = { actions.onDeleteDoctor(contact.id) },
                )
                HorizontalDivider(color = TaskRxColors.Divider)
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AddAppointmentForm(
    state: AppointmentsState,
    actions: AppointmentsActions,
    now: () -> Long,
) {
    Column(Modifier.fillMaxWidth().padding(16.dp)) {
        FieldLabel("Appointment", Modifier.padding(top = 0.dp))
        OutlinedTextField(
            value = state.appointmentTitle,
            onValueChange = actions.onAppointmentTitle,
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            singleLine = true,
            label = { Text("Title") },
            placeholder = { Text("e.g. Cardiology follow-up") },
        )

        if (state.doctors.isNotEmpty()) {
            FieldLabel("Use saved doctor")
            FlowRow(
                Modifier.padding(top = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                for (doctor in state.doctors) {
                    FilterChip(
                        selected = state.appointmentDoctorName.equals(doctor.name, ignoreCase = true),
                        onClick = { actions.onPickDoctorForAppointment(doctor) },
                        label = { Text(doctor.name) },
                    )
                }
            }
        }

        SchedulePicker(
            value = onceTimes(state.appointmentAt),
            onChange = { schedule -> (schedule as? OnceTimes)?.let { actions.onAppointmentAt(it.at) } },
            now = now,
            offerDoseUnits = false,
        )

        OutlinedTextField(
            value = state.appointmentDoctorName,
            onValueChange = actions.onAppointmentDoctorName,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
            singleLine = true,
            label = { Text("Doctor (optional)") },
        )
        OutlinedTextField(
            value = state.appointmentClinic,
            onValueChange = actions.onAppointmentClinic,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
            singleLine = true,
            label = { Text("Clinic (optional)") },
        )
        OutlinedTextField(
            value = state.appointmentPhone,
            onValueChange = actions.onAppointmentPhone,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
            singleLine = true,
            label = { Text("Phone (optional)") },
        )
        OutlinedTextField(
            value = state.appointmentAddress,
            onValueChange = actions.onAppointmentAddress,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
            singleLine = true,
            label = { Text("Location / address (optional)") },
        )
        OutlinedTextField(
            value = state.appointmentNotes,
            onValueChange = actions.onAppointmentNotes,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
            singleLine = true,
            label = { Text("Notes (optional)") },
        )

        PrimaryButton(
            "Save appointment",
            actions.onSaveAppointment,
            Modifier.padding(top = 16.dp),
            enabled = state.canSaveAppointment,
            busy = state.savingAppointment,
        )
        TextButton(onClick = actions.onCancelAddAppointment, Modifier.padding(top = 4.dp)) {
            Text("Cancel")
        }
    }
}

@Composable
private fun AppointmentItem(
    row: AppointmentRow,
    onEdit: () -> Unit,
    onDial: (String) -> Unit,
    onMap: (String) -> Unit,
) {
    val details = row.details
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
        Text(row.reminder.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
        Text(
            row.displayAt?.let(::formatFullDayTime) ?: describeSchedule(row.reminder.schedule),
            Modifier.padding(top = 2.dp),
            color = TaskRxColors.Accent,
            fontSize = 14.sp,
            fontWeight = FontWeight.Medium,
        )
        val subtitle =
            listOfNotNull(details.doctorName, details.clinic).joinToString(" · ")
        if (subtitle.isNotEmpty()) {
            Text(subtitle, Modifier.padding(top = 2.dp), color = TaskRxColors.BodyText, fontSize = 14.sp)
        }
        details.address?.let { addr ->
            Text(addr, Modifier.padding(top = 2.dp), color = TaskRxColors.Secondary, fontSize = 13.sp)
        }
        details.notes?.let { notes ->
            Text(notes, Modifier.padding(top = 2.dp), color = TaskRxColors.Secondary, fontSize = 13.sp)
        }
        Row(
            Modifier.fillMaxWidth().padding(top = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            details.phone?.let { phone ->
                TextButton(
                    onClick = { onDial(phone) },
                    modifier = Modifier.semantics { contentDescription = "Call for ${row.reminder.name}" },
                ) { Text("Call") }
            }
            details.address?.let { addr ->
                TextButton(
                    onClick = { onMap(addr) },
                    modifier = Modifier.semantics { contentDescription = "Map for ${row.reminder.name}" },
                ) { Text("Map") }
            }
            TextButton(
                onClick = onEdit,
                modifier = Modifier.semantics { contentDescription = "Edit ${row.reminder.name}" },
            ) { Text("Edit") }
        }
    }
}

@Composable
private fun DoctorForm(
    state: AppointmentsState,
    actions: AppointmentsActions,
) {
    Column(Modifier.fillMaxWidth().padding(16.dp)) {
        FieldLabel(if (state.editingDoctorId != null) "Edit doctor" else "Add doctor", Modifier.padding(top = 0.dp))
        OutlinedTextField(
            value = state.doctorName,
            onValueChange = actions.onDoctorName,
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            singleLine = true,
            label = { Text("Name") },
            placeholder = { Text("e.g. Dr. Patel") },
        )
        OutlinedTextField(
            value = state.doctorClinic,
            onValueChange = actions.onDoctorClinic,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
            singleLine = true,
            label = { Text("Clinic (optional)") },
        )
        OutlinedTextField(
            value = state.doctorPhone,
            onValueChange = actions.onDoctorPhone,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
            singleLine = true,
            label = { Text("Phone (optional)") },
        )
        OutlinedTextField(
            value = state.doctorAddress,
            onValueChange = actions.onDoctorAddress,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
            singleLine = true,
            label = { Text("Address (optional)") },
        )
        PrimaryButton(
            if (state.editingDoctorId != null) "Save doctor" else "Add doctor",
            actions.onSaveDoctor,
            Modifier.padding(top = 16.dp),
            enabled = state.canSaveDoctor,
        )
        TextButton(onClick = actions.onCancelDoctorForm, Modifier.padding(top = 4.dp)) {
            Text("Cancel")
        }
    }
}

@Composable
private fun DoctorItem(
    contact: DoctorContact,
    onDial: (String) -> Unit,
    onMap: (String) -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
        Text(contact.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
        if (contact.clinic.isNotBlank()) {
            Text(contact.clinic, Modifier.padding(top = 2.dp), color = TaskRxColors.BodyText, fontSize = 14.sp)
        }
        if (contact.phone.isNotBlank()) {
            Text(contact.phone, Modifier.padding(top = 2.dp), color = TaskRxColors.Secondary, fontSize = 13.sp)
        }
        if (contact.address.isNotBlank()) {
            Text(contact.address, Modifier.padding(top = 2.dp), color = TaskRxColors.Secondary, fontSize = 13.sp)
        }
        Row(
            Modifier.fillMaxWidth().padding(top = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (contact.phone.isNotBlank()) {
                TextButton(
                    onClick = { onDial(contact.phone) },
                    modifier = Modifier.semantics { contentDescription = "Call ${contact.name}" },
                ) { Text("Call") }
            }
            if (contact.address.isNotBlank()) {
                TextButton(
                    onClick = { onMap(contact.address) },
                    modifier = Modifier.semantics { contentDescription = "Map ${contact.name}" },
                ) { Text("Map") }
            }
            TextButton(
                onClick = onEdit,
                modifier = Modifier.semantics { contentDescription = "Edit ${contact.name}" },
            ) { Text("Edit") }
            TextButton(
                onClick = onDelete,
                modifier = Modifier.semantics { contentDescription = "Remove ${contact.name}" },
            ) { Text("Remove", color = TaskRxColors.Error) }
        }
    }
}

private fun launchExternal(context: Context, intent: Intent, onUnavailable: () -> Unit) {
    try {
        val safeIntent =
            Intent(intent).apply {
                if (context !is android.app.Activity) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        context.startActivity(safeIntent)
    } catch (_: ActivityNotFoundException) {
        onUnavailable()
    }
}
