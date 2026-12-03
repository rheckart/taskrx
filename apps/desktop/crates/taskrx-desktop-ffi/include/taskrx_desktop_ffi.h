#ifndef TASKRX_DESKTOP_FFI_H
#define TASKRX_DESKTOP_FFI_H

#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct TaskRxApp TaskRxApp;
typedef void (*TaskRxNotifyFn)(void *user_data);

TaskRxApp *taskrx_app_new(void);
void taskrx_app_free(TaskRxApp *app);
void taskrx_app_set_notify(TaskRxApp *app, TaskRxNotifyFn cb, void *user_data);
void taskrx_app_start_live(TaskRxApp *app);
bool taskrx_app_load_scene(TaskRxApp *app, const char *scene_name);
char *taskrx_app_list_scenes_json(void);
char *taskrx_app_snapshot_json(TaskRxApp *app);
void taskrx_app_dispatch_json(TaskRxApp *app, const char *action_json);
void taskrx_app_tick(TaskRxApp *app);
void taskrx_string_free(char *ptr);

#ifdef __cplusplus
}
#endif

#endif /* TASKRX_DESKTOP_FFI_H */
