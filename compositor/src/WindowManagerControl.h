#pragma once

#include <stdbool.h>
#include <stdint.h>
#include <sys/types.h>

struct wl_client;

#define MOSAIC_WINDOW_MANAGER_CONTROL_API "mosaic-window-manager-control-v1"

struct mosaic_window_manager_control_api
{
        void *context;
        bool (*register_application)(
                void *context,
                struct wl_client *client,
                const char *catalogue_id,
                uint64_t run_id,
                pid_t leader_pid);
        bool (*unregister_application)(void *context, struct wl_client *client, uint64_t run_id);
        bool (*activate_application)(void *context, struct wl_client *client, uint64_t run_id);
        bool (*activate_shell)(void *context, struct wl_client *client);
};
