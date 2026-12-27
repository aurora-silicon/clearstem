/* Real Wayland surfaces. Measure presentation intervals, not GPU execution time. */
#include <gtk/gtk.h>
#include <stdio.h>
static GMainLoop *loop;
static int ticks, count, missed;
static gint64 last, first;
static GtkWidget *label;
static gboolean update(GtkWidget *widget, GdkFrameClock *clock, gpointer data) {
    gint64 tick=gdk_frame_clock_get_frame_counter(clock);
    GdkFrameTimings *timing=gdk_frame_clock_get_timings(clock,tick-5);
    if (timing && ticks>12) {
        gint64 t=gdk_frame_timings_get_presentation_time(timing);
        if (t>last) {
            if (!last) first=t;
            else if (t-last>25000) missed++;
            last=t;
            count++;
        }
    }
    gtk_label_set_text(GTK_LABEL(label),ticks%2 ?
        "Aa  Heao8   175%   /   0123456789" : "Aa  Heao8   175%   /   0123456788");
    if (++ticks>=90) {
        GdkSurface *s=gtk_native_get_surface(gtk_widget_get_native(widget));
        GdkMonitor *m=gdk_display_get_monitor_at_surface(gdk_surface_get_display(s),s);
        GskRenderer *r=gtk_native_get_renderer(gtk_widget_get_native(widget));
        printf("%s,%s,%s,%s,%.3f,%d,%.3f,%d\n",g_getenv("CLEARSTEM_MODE"),
            (char*)data,gdk_monitor_get_connector(m),G_OBJECT_TYPE_NAME(r),gdk_surface_get_scale(s),
            count,count>1?(last-first)/1000./(count-1):-1.,missed);
        g_main_loop_quit(loop);
        return G_SOURCE_REMOVE;
    }
    return G_SOURCE_CONTINUE;
}
int main(int argc,char **argv) {
    gtk_init();
    gboolean dark=argc>1 && !strcmp(argv[1],"dark");
    GtkWidget *win=gtk_window_new();
    gtk_window_set_title(GTK_WINDOW(win),"Clearstem display test");
    gtk_window_set_default_size(GTK_WINDOW(win),420,100);
    label=gtk_label_new("Clearstem");
    GtkCssProvider *css=gtk_css_provider_new();
    gtk_css_provider_load_from_string(css,dark ?
        "window {background:black;} label {color:white;font: 14px Inter;}" :
        "window {background:white;} label {color:black;font: 14px Inter;}");
    gtk_style_context_add_provider_for_display(gtk_widget_get_display(win),
        GTK_STYLE_PROVIDER(css),GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
    gtk_window_set_child(GTK_WINDOW(win),label);
    gtk_widget_add_tick_callback(label,update,dark?"dark":"light",NULL);
    loop=g_main_loop_new(NULL,FALSE);
    gtk_window_present(GTK_WINDOW(win));
    g_main_loop_run(loop);
    gtk_window_destroy(GTK_WINDOW(win));
    return count>1?0:1;
}
