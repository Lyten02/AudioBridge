#include "my_application.h"

#include <flutter_linux/flutter_linux.h>
#include <unistd.h>

#include "flutter/generated_plugin_registrant.h"

// The AudioBridge window. One instance per session: a second launch is handed over D-Bus to the running one, which
// raises its window (`--pair`: with the pairing code). `--fake` (developer samples) runs beside the real window as an independent instance.

namespace {
// Wayland app id and X11 window class: window rules and the desktop file of AudioBridge match it. Not the
// GApplication id, which must contain a dot.
constexpr char kWindowClass[] = "audiobridge";
constexpr char kTitle[] = "AudioBridge";
// Command line argument, application action and method of the Dart side (lib/ui/pairing_requests.dart).
constexpr char kPairArgument[] = "--pair";
constexpr char kPair[] = "pair";
constexpr char kWindowChannel[] = "audiobridge/window";
// Everything fits without scrolling, the taps of a single earbud included.
constexpr int kDefaultWidth = 728;
constexpr int kDefaultHeight = 592;
}  // namespace

struct _MyApplication {
  GtkApplication parent_instance;
  char** dart_entrypoint_arguments;
  FlMethodChannel* window_channel;
};

G_DEFINE_TYPE(MyApplication, my_application, GTK_TYPE_APPLICATION)

// Shows the window of a running instance. A Wayland client may not focus itself without a token from the launcher, and
// Hyprland (Omarchy) ignores even that by default, so there the compositor is asked directly.
static void raise_window(GtkWindow* window) {
  gtk_window_present(window);
  if (g_getenv("HYPRLAND_INSTANCE_SIGNATURE") == nullptr) return;

  g_autofree gchar* focus = g_strdup_printf(
      "hl.dsp.focus({ window = \"pid:%d\" })", static_cast<int>(getpid()));
  const gchar* argv[] = {"hyprctl", "dispatch", focus, nullptr};
  g_autoptr(GError) error = nullptr;
  if (!g_spawn_async(nullptr, const_cast<gchar**>(argv), nullptr,
                     static_cast<GSpawnFlags>(G_SPAWN_SEARCH_PATH |
                                              G_SPAWN_STDOUT_TO_DEV_NULL),
                     nullptr, nullptr, nullptr, &error)) {
    g_warning("could not ask Hyprland for focus: %s", error->message);
  }
}

// The window appears with its first frame, so it never flashes empty.
static void first_frame_cb(MyApplication* self, FlView* view) {
  gtk_widget_show(gtk_widget_get_toplevel(GTK_WIDGET(view)));
}

// Implements GApplication::activate: the first launch and, in the running instance, every later one.
static void my_application_activate(GApplication* application) {
  MyApplication* self = MY_APPLICATION(application);

  GList* windows = gtk_application_get_windows(GTK_APPLICATION(application));
  if (windows != nullptr) {
    raise_window(GTK_WINDOW(windows->data));
    return;
  }

  GtkWindow* window =
      GTK_WINDOW(gtk_application_window_new(GTK_APPLICATION(application)));
  gtk_window_set_default_size(window, kDefaultWidth, kDefaultHeight);
  gtk_window_set_title(window, kTitle);

  g_autoptr(FlDartProject) project = fl_dart_project_new();
  fl_dart_project_set_dart_entrypoint_arguments(
      project, self->dart_entrypoint_arguments);

  FlView* view = fl_view_new(project);
  gtk_widget_show(GTK_WIDGET(view));
  gtk_container_add(GTK_CONTAINER(window), GTK_WIDGET(view));

  // Rendering starts only once the view is realized.
  g_signal_connect_swapped(view, "first-frame", G_CALLBACK(first_frame_cb),
                           self);
  gtk_widget_realize(GTK_WIDGET(view));

  fl_register_plugins(FL_PLUGIN_REGISTRY(view));

  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  self->window_channel = fl_method_channel_new(
      fl_engine_get_binary_messenger(fl_view_get_engine(view)), kWindowChannel,
      FL_METHOD_CODEC(codec));

  gtk_widget_grab_focus(GTK_WIDGET(view));
}

// A later `--pair`, handed over by its process: raises the window and shows the code in it.
static void pair_cb(GSimpleAction* action, GVariant* parameter, gpointer data) {
  MyApplication* self = MY_APPLICATION(data);
  g_application_activate(G_APPLICATION(self));
  fl_method_channel_invoke_method(self->window_channel, kPair, nullptr, nullptr,
                                  nullptr, nullptr);
}

// Implements GApplication::local_command_line.
static gboolean my_application_local_command_line(GApplication* application,
                                                  gchar*** arguments,
                                                  int* exit_status) {
  MyApplication* self = MY_APPLICATION(application);
  // Strip out the first argument as it is the binary name.
  self->dart_entrypoint_arguments = g_strdupv(*arguments + 1);

  const gboolean pair =
      g_strcmp0(self->dart_entrypoint_arguments[0], kPairArgument) == 0;
  if (self->dart_entrypoint_arguments[0] != nullptr && !pair) {
    g_application_set_flags(application, G_APPLICATION_NON_UNIQUE);
  }

  g_autoptr(GError) error = nullptr;
  if (!g_application_register(application, nullptr, &error)) {
    g_warning("Failed to register: %s", error->message);
    *exit_status = 1;
    return TRUE;
  }

  if (pair && g_application_get_is_remote(application)) {
    g_action_group_activate_action(G_ACTION_GROUP(application), kPair, nullptr);
  } else {
    g_application_activate(application);
  }
  *exit_status = 0;

  return TRUE;
}

// Implements GApplication::startup.
static void my_application_startup(GApplication* application) {
  G_APPLICATION_CLASS(my_application_parent_class)->startup(application);

  // GTK is initialized here and has taken the program name as the class; X11 reads this, Wayland g_get_prgname().
  gdk_set_program_class(kWindowClass);

  g_autoptr(GSimpleAction) pair = g_simple_action_new(kPair, nullptr);
  g_signal_connect(pair, "activate", G_CALLBACK(pair_cb), application);
  g_action_map_add_action(G_ACTION_MAP(application), G_ACTION(pair));
}

// Implements GObject::dispose.
static void my_application_dispose(GObject* object) {
  MyApplication* self = MY_APPLICATION(object);
  g_clear_pointer(&self->dart_entrypoint_arguments, g_strfreev);
  g_clear_object(&self->window_channel);
  G_OBJECT_CLASS(my_application_parent_class)->dispose(object);
}

static void my_application_class_init(MyApplicationClass* klass) {
  G_APPLICATION_CLASS(klass)->activate = my_application_activate;
  G_APPLICATION_CLASS(klass)->local_command_line =
      my_application_local_command_line;
  G_APPLICATION_CLASS(klass)->startup = my_application_startup;
  G_OBJECT_CLASS(klass)->dispose = my_application_dispose;
}

static void my_application_init(MyApplication* self) {}

MyApplication* my_application_new() {
  g_set_prgname(kWindowClass);

  return MY_APPLICATION(g_object_new(my_application_get_type(),
                                     "application-id", APPLICATION_ID, nullptr));
}
