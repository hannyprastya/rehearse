package dev.rehearse.helper;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;

import org.json.JSONArray;
import org.json.JSONObject;

import android.net.LocalServerSocket;
import android.net.LocalSocket;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.TimeoutException;

/**
 * Rehearse's helper on an Android device: the screen's tree, touches and
 * typing through the system's own UiAutomation, answered one JSON line per
 * request over an abstract Unix socket, which only the shell (that is, adb)
 * may connect to, and only with the run's token. Started by
 * {@code am instrument}; Rehearse removes the package when its run ends.
 */
public class Helper extends Instrumentation {
    /** Who may connect: the shell, which adb's forwarded connections are; and root. */
    private static final int SHELL = 2000;

    private String socket = "rehearse-helper";
    private String token = "";
    private UiAutomation ui;

    @Override
    public void onCreate(Bundle args) {
        super.onCreate(args);
        if (args != null) {
            socket = args.getString("socket", socket);
            token = args.getString("token", token);
        }
        start();
    }

    @Override
    public void onStart() {
        ui = getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
        AccessibilityServiceInfo info = ui.getServiceInfo();
        info.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
                | AccessibilityServiceInfo.FLAG_INCLUDE_NOT_IMPORTANT_VIEWS
                | AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS;
        ui.setServiceInfo(info);
        try {
            LocalServerSocket server = new LocalServerSocket(socket);
            while (true) {
                try (LocalSocket s = server.accept()) {
                    int uid = s.getPeerCredentials().getUid();
                    if (uid == SHELL || uid == 0) {
                        serve(s);
                    }
                } catch (IOException e) {
                    // The next connection.
                }
            }
        } catch (IOException e) {
            Bundle b = new Bundle();
            b.putString("error", e.toString());
            finish(1, b);
        }
    }

    private void serve(LocalSocket s) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(s.getInputStream(), StandardCharsets.UTF_8));
        OutputStream out = s.getOutputStream();
        // The first line is the run's token: a connection without it is closed unanswered.
        String first = in.readLine();
        if (first == null || token.isEmpty() || !token.equals(first.trim())) {
            return;
        }
        String line;
        while ((line = in.readLine()) != null) {
            JSONObject res = new JSONObject();
            try {
                JSONObject req = new JSONObject(line);
                res.put("id", req.opt("id"));
                answer(req, res);
            } catch (Exception e) {
                try {
                    res.put("error", e.toString());
                } catch (Exception ignored) {
                    // A JSON object takes a string.
                }
            }
            out.write((res.toString() + "\n").getBytes(StandardCharsets.UTF_8));
            out.flush();
        }
    }

    private void answer(JSONObject req, JSONObject res) throws Exception {
        String op = req.getString("op");
        switch (op) {
            case "ping":
                break;
            case "tree":
                res.put("elements", tree());
                break;
            case "shows":
                forget();
                res.put("shown", showsAnApp());
                break;
            case "tap":
                tap((float) req.getDouble("x"), (float) req.getDouble("y"), 50);
                break;
            case "doubleTap":
                tap((float) req.getDouble("x"), (float) req.getDouble("y"), 40);
                SystemClock.sleep(90);
                tap((float) req.getDouble("x"), (float) req.getDouble("y"), 40);
                break;
            case "longPress":
                tap((float) req.getDouble("x"), (float) req.getDouble("y"), req.optLong("ms", 1000));
                break;
            case "swipe":
                swipe((float) req.getDouble("x1"), (float) req.getDouble("y1"), (float) req.getDouble("x2"),
                        (float) req.getDouble("y2"), req.optLong("ms", 400));
                break;
            case "setText":
                setText(req.getString("text"), false);
                break;
            case "type":
                setText(req.getString("text"), true);
                break;
            case "idle":
                try {
                    ui.waitForIdle(req.optLong("quiet", 300), req.optLong("timeout", 2000));
                    res.put("idle", true);
                } catch (TimeoutException e) {
                    res.put("idle", false);
                }
                break;
            default:
                throw new IllegalArgumentException("no op " + op);
        }
    }

    /** Every window's nodes, the back window first, as UIAutomator's dump names their attributes. */
    private JSONArray tree() throws Exception {
        JSONArray out = new JSONArray();
        if (!showsAnApp()) {
            forget();
        }
        List<AccessibilityWindowInfo> windows = new ArrayList<>(ui.getWindows());
        Collections.sort(windows, (a, b) -> Integer.compare(a.getLayer(), b.getLayer()));
        if (windows.isEmpty()) {
            AccessibilityNodeInfo root = ui.getRootInActiveWindow();
            if (root != null) {
                walk(root, 0, out, 0);
            }
        }
        for (AccessibilityWindowInfo w : windows) {
            AccessibilityNodeInfo root = w.getRoot();
            if (root != null) {
                walk(root, 0, out, 0);
            }
        }
        return out;
    }

    /** Whether an app's window is among those known, and can be read. A lock screen is no app's. */
    private boolean showsAnApp() {
        for (AccessibilityWindowInfo w : ui.getWindows()) {
            if (w.getType() == AccessibilityWindowInfo.TYPE_APPLICATION && w.getRoot() != null) {
                return true;
            }
        }
        return false;
    }

    /**
     * Forgets the windows known, so Android is asked again. It keeps them until it is told of a change, and
     * is not told of all of them while another user comes to the front: it can go on knowing the lock screen
     * alone, with that user's app on the screen.
     */
    private void forget() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            ui.clearCache();
        } else {
            // Before Android 14 the same comes with a change of what the service asks for.
            ui.setServiceInfo(ui.getServiceInfo());
        }
    }

    private void walk(AccessibilityNodeInfo n, int parent, JSONArray out, int depth) throws Exception {
        if (out.length() >= 5000 || depth > 60) {
            return;
        }
        int me = out.length() + 1;
        Rect r = new Rect();
        n.getBoundsInScreen(r);
        JSONObject a = new JSONObject();
        a.put("class", s(n.getClassName()));
        a.put("resource-id", s(n.getViewIdResourceName()));
        a.put("text", n.isShowingHintText() ? "" : s(n.getText()));
        a.put("content-desc", s(n.getContentDescription()));
        a.put("hint", s(n.getHintText()));
        a.put("checkable", String.valueOf(n.isCheckable()));
        a.put("checked", String.valueOf(n.isChecked()));
        a.put("clickable", String.valueOf(n.isClickable()));
        a.put("enabled", String.valueOf(n.isEnabled()));
        a.put("focusable", String.valueOf(n.isFocusable()));
        a.put("focused", String.valueOf(n.isFocused()));
        a.put("scrollable", String.valueOf(n.isScrollable()));
        a.put("long-clickable", String.valueOf(n.isLongClickable()));
        a.put("password", String.valueOf(n.isPassword()));
        a.put("selected", String.valueOf(n.isSelected()));
        a.put("bounds", "[" + r.left + "," + r.top + "][" + r.right + "," + r.bottom + "]");
        JSONObject e = new JSONObject();
        e.put("node", me);
        if (parent > 0) {
            e.put("parent", parent);
        }
        e.put("attrs", a);
        out.put(e);
        for (int i = 0; i < n.getChildCount(); i++) {
            AccessibilityNodeInfo c = n.getChild(i);
            if (c != null) {
                walk(c, me, out, depth + 1);
            }
        }
    }

    private static String s(CharSequence c) {
        return c == null ? "" : c.toString();
    }

    /** One finger's event. Said to be a finger: to a touch of no known kind, Flutter shows no Paste menu. */
    private void inject(int action, long down, long at, float x, float y) {
        MotionEvent.PointerProperties finger = new MotionEvent.PointerProperties();
        finger.id = 0;
        finger.toolType = MotionEvent.TOOL_TYPE_FINGER;
        MotionEvent.PointerCoords place = new MotionEvent.PointerCoords();
        place.x = x;
        place.y = y;
        place.pressure = 1;
        place.size = 1;
        MotionEvent e = MotionEvent.obtain(down, at, action, 1, new MotionEvent.PointerProperties[] {finger},
                new MotionEvent.PointerCoords[] {place}, 0, 0, 1, 1, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0);
        ui.injectInputEvent(e, true);
        e.recycle();
    }

    private void tap(float x, float y, long holdMs) {
        long down = SystemClock.uptimeMillis();
        inject(MotionEvent.ACTION_DOWN, down, down, x, y);
        SystemClock.sleep(holdMs);
        inject(MotionEvent.ACTION_UP, down, SystemClock.uptimeMillis(), x, y);
    }

    private void swipe(float x1, float y1, float x2, float y2, long ms) {
        long down = SystemClock.uptimeMillis();
        inject(MotionEvent.ACTION_DOWN, down, down, x1, y1);
        int steps = (int) Math.max(5, ms / 16);
        for (int i = 1; i <= steps; i++) {
            float f = (float) i / steps;
            SystemClock.sleep(ms / steps);
            inject(MotionEvent.ACTION_MOVE, down, SystemClock.uptimeMillis(), x1 + (x2 - x1) * f, y1 + (y2 - y1) * f);
        }
        inject(MotionEvent.ACTION_UP, down, SystemClock.uptimeMillis(), x2, y2);
    }

    /**
     * What has the input focus, the keyboard's own keys aside: once a key was pressed rather than the
     * screen touched, a button of the keyboard's can be focused in its window beside the field in the app's,
     * and the system names either.
     */
    private AccessibilityNodeInfo focusedField() {
        for (AccessibilityWindowInfo w : ui.getWindows()) {
            AccessibilityNodeInfo root = w.getType() == AccessibilityWindowInfo.TYPE_INPUT_METHOD ? null : w.getRoot();
            AccessibilityNodeInfo found = root == null ? null : root.findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
            if (found != null && found.isEditable()) {
                return found;
            }
        }
        return ui.findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
    }

    /** The focused field's text, set whole, or with `text` added at its end: any language. */
    private void setText(String text, boolean append) {
        AccessibilityNodeInfo field = focusedField();
        if (field == null) {
            throw new IllegalStateException("no field has the focus");
        }
        String now = field.isShowingHintText() ? "" : s(field.getText());
        String whole = append ? now + text : text;
        Bundle args = new Bundle();
        args.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, whole);
        if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) {
            throw new IllegalStateException("the field would not take the text");
        }
        Bundle sel = new Bundle();
        sel.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, whole.length());
        sel.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, whole.length());
        field.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, sel);
    }
}
