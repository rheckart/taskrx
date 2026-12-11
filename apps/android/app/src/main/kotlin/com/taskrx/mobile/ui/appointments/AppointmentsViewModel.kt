package com.taskrx.mobile.ui.appointments

import android.util.Log
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.onceTimes
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import com.taskrx.mobile.appointments.APPOINTMENT_TAG
import com.taskrx.mobile.appointments.AppointmentDetails
import com.taskrx.mobile.appointments.DoctorContact
import com.taskrx.mobile.appointments.appointmentMoment
import com.taskrx.mobile.appointments.filterAppointments
import com.taskrx.mobile.appointments.formatAppointmentInstructions
import com.taskrx.mobile.appointments.parseAppointmentInstructions
import com.taskrx.mobile.appointments.resolveAppointmentContact
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import com.taskrx.mobile.ui.forms.ScheduleType
import com.taskrx.mobile.ui.forms.defaultSchedule
import com.taskrx.core.domain.OnceTimes
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class AppointmentRow(
    val reminder: Reminder,
    val details: AppointmentDetails,
    val displayAt: Long?,
)

data class AppointmentsState(
    val loading: Boolean = true,
    val refreshing: Boolean = false,
    val error: String? = null,
    val appointments: List<AppointmentRow> = emptyList(),
    val doctors: List<DoctorContact> = emptyList(),
    val addingAppointment: Boolean = false,
    val appointmentTitle: String = "",
    val appointmentAt: Long = 0L,
    val appointmentDoctorName: String = "",
    val appointmentClinic: String = "",
    val appointmentPhone: String = "",
    val appointmentAddress: String = "",
    val appointmentNotes: String = "",
    val savingAppointment: Boolean = false,
    val editingDoctorId: String? = null,
    val addingDoctor: Boolean = false,
    val doctorName: String = "",
    val doctorClinic: String = "",
    val doctorPhone: String = "",
    val doctorAddress: String = "",
) {
    val canSaveAppointment: Boolean
        get() = appointmentTitle.trim().isNotEmpty() && appointmentAt > 0L && !savingAppointment

    val doctorFormOpen: Boolean
        get() = addingDoctor || editingDoctorId != null

    val canSaveDoctor: Boolean
        get() = doctorName.trim().isNotEmpty()
}

/**
 * Lists Task Reminders tagged `"appointment"` alongside device-local [DoctorContact] entries,
 * and handles quick appointment creation (always as `ReminderKind.Task` per ADR 0001) and
 * local doctor contact management.
 */
class AppointmentsViewModel(
    private val app: AppContainer,
    private val log: (String, Throwable) -> Unit = { what, e -> Log.e("appointments", what, e) },
    private val toast: (ToastRequest) -> Unit = app.toaster::show,
) : ViewModel() {
    private val mutable = MutableStateFlow(AppointmentsState())
    val state: StateFlow<AppointmentsState> = mutable

    fun refresh(pulled: Boolean = false): Job =
        viewModelScope.launch {
            if (pulled) mutable.update { it.copy(refreshing = true) }
            try {
                val now = app.clock()
                val contacts = app.doctorContacts.list()
                val tasks =
                    app.reminders.list(
                        userId = app.session.userId,
                        kind = ReminderKind.Task,
                        includeInactive = false,
                        profileId = app.activeProfileId.value,
                    )
                val rows =
                    filterAppointments(tasks)
                        .map { reminder ->
                            val parsed = parseAppointmentInstructions(reminder.instructions)
                            val resolved = resolveAppointmentContact(parsed, contacts)
                            AppointmentRow(
                                reminder = reminder,
                                details = resolved,
                                displayAt = appointmentMoment(reminder, now),
                            )
                        }
                        .sortedWith(compareBy<AppointmentRow> { it.displayAt ?: Long.MAX_VALUE }.thenBy { it.reminder.name.lowercase() })
                mutable.update {
                    it.copy(
                        appointments = rows,
                        doctors = contacts,
                        error = null,
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("loading appointments failed", e)
                mutable.update { it.copy(error = e.message ?: app.appContext.getString(R.string.appointments_error_unknown)) }
            } finally {
                mutable.update { it.copy(loading = false, refreshing = false) }
            }
        }

    fun startAddAppointment() {
        val defaultAt = (defaultSchedule(ScheduleType.Once, app.clock()) as OnceTimes).at
        mutable.update {
            it.copy(
                addingAppointment = true,
                appointmentTitle = "",
                appointmentAt = defaultAt,
                appointmentDoctorName = "",
                appointmentClinic = "",
                appointmentPhone = "",
                appointmentAddress = "",
                appointmentNotes = "",
                savingAppointment = false,
            )
        }
    }

    fun cancelAddAppointment() = mutable.update { it.copy(addingAppointment = false) }

    fun setAppointmentTitle(value: String) = mutable.update { it.copy(appointmentTitle = value) }

    fun setAppointmentAt(at: Long) = mutable.update { it.copy(appointmentAt = at) }

    fun setAppointmentDoctorName(value: String) = mutable.update { it.copy(appointmentDoctorName = value) }

    fun setAppointmentClinic(value: String) = mutable.update { it.copy(appointmentClinic = value) }

    fun setAppointmentPhone(value: String) = mutable.update { it.copy(appointmentPhone = value) }

    fun setAppointmentAddress(value: String) = mutable.update { it.copy(appointmentAddress = value) }

    fun setAppointmentNotes(value: String) = mutable.update { it.copy(appointmentNotes = value) }

    fun pickDoctorForAppointment(contact: DoctorContact) =
        mutable.update {
            it.copy(
                appointmentDoctorName = contact.name,
                appointmentClinic = contact.clinic,
                appointmentPhone = contact.phone,
                appointmentAddress = contact.address,
            )
        }

    fun saveAppointment(): Job =
        viewModelScope.launch {
            val current = mutable.value
            if (!current.canSaveAppointment) return@launch
            mutable.update { it.copy(savingAppointment = true) }
            try {
                val userId = app.session.userId
                val instructions =
                    formatAppointmentInstructions(
                        AppointmentDetails(
                            doctorName = current.appointmentDoctorName,
                            clinic = current.appointmentClinic,
                            phone = current.appointmentPhone,
                            address = current.appointmentAddress,
                            notes = current.appointmentNotes,
                        ),
                    )
                app.reminders.create(
                    CreateReminderInput(
                        userId = userId,
                        kind = ReminderKind.Task,
                        name = current.appointmentTitle.trim(),
                        schedule = onceTimes(current.appointmentAt),
                        instructions = instructions,
                        tags = listOf(APPOINTMENT_TAG),
                        profileId = app.activeProfileId.value,
                    ),
                )
                app.notifications.rescheduleAfterWrite(userId)
                toast(ToastRequest(app.appContext.getString(R.string.appointments_toast_added), ToastKind.Success))
                mutable.update { it.copy(addingAppointment = false, savingAppointment = false) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("saving appointment failed", e)
                mutable.update { it.copy(savingAppointment = false) }
                toast(ToastRequest(app.appContext.getString(R.string.appointments_toast_save_failed), ToastKind.Error))
            }
            refresh()
        }

    fun startAddDoctor() =
        mutable.update {
            it.copy(
                addingDoctor = true,
                editingDoctorId = null,
                doctorName = "",
                doctorClinic = "",
                doctorPhone = "",
                doctorAddress = "",
            )
        }

    fun startEditDoctor(contact: DoctorContact) =
        mutable.update {
            it.copy(
                addingDoctor = false,
                editingDoctorId = contact.id,
                doctorName = contact.name,
                doctorClinic = contact.clinic,
                doctorPhone = contact.phone,
                doctorAddress = contact.address,
            )
        }

    fun cancelDoctorForm() =
        mutable.update {
            it.copy(
                addingDoctor = false,
                editingDoctorId = null,
                doctorName = "",
                doctorClinic = "",
                doctorPhone = "",
                doctorAddress = "",
            )
        }

    fun setDoctorName(value: String) = mutable.update { it.copy(doctorName = value) }

    fun setDoctorClinic(value: String) = mutable.update { it.copy(doctorClinic = value) }

    fun setDoctorPhone(value: String) = mutable.update { it.copy(doctorPhone = value) }

    fun setDoctorAddress(value: String) = mutable.update { it.copy(doctorAddress = value) }

    fun saveDoctor(): Job =
        viewModelScope.launch {
            val current = mutable.value
            if (!current.canSaveDoctor) return@launch
            try {
                val editingId = current.editingDoctorId
                if (editingId != null) {
                    app.doctorContacts.upsert(
                        DoctorContact(
                            id = editingId,
                            name = current.doctorName,
                            clinic = current.doctorClinic,
                            phone = current.doctorPhone,
                            address = current.doctorAddress,
                        ),
                    )
                    toast(ToastRequest(app.appContext.getString(R.string.appointments_toast_doctor_updated), ToastKind.Success))
                } else {
                    app.doctorContacts.create(
                        name = current.doctorName,
                        clinic = current.doctorClinic,
                        phone = current.doctorPhone,
                        address = current.doctorAddress,
                    )
                    toast(ToastRequest(app.appContext.getString(R.string.appointments_toast_doctor_saved), ToastKind.Success))
                }
                cancelDoctorForm()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("saving doctor contact failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.appointments_toast_doctor_save_failed), ToastKind.Error))
            }
            refresh()
        }

    fun deleteDoctor(id: String): Job =
        viewModelScope.launch {
            try {
                app.doctorContacts.delete(id)
                toast(ToastRequest(app.appContext.getString(R.string.appointments_toast_doctor_removed), ToastKind.Info))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("removing doctor contact failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.appointments_toast_doctor_remove_failed), ToastKind.Error))
            }
            refresh()
        }
}
