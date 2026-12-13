package dev.rehearse.examples.plain;

import android.app.Activity;
import android.os.Bundle;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.GestureDetector;
import android.view.MotionEvent;
import android.widget.EditText;
import android.widget.TextView;

/**
 * A sign-in screen in plain Java: a PIN field, a button and a line that
 * answers; a line that answers a double tap; a name field echoed back, in
 * whatever language it is typed.
 */
public class MainActivity extends Activity {
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        setContentView(R.layout.main);
        EditText pin = findViewById(R.id.pin);
        TextView answer = findViewById(R.id.answer);
        findViewById(R.id.signIn).setOnClickListener(v ->
            answer.setText("1234".equals(pin.getText().toString()) ? "Welcome back" : "Wrong PIN"));

        TextView wave = findViewById(R.id.wave);
        GestureDetector taps = new GestureDetector(this, new GestureDetector.SimpleOnGestureListener() {
            @Override
            public boolean onDown(MotionEvent e) {
                return true;
            }

            @Override
            public boolean onDoubleTap(MotionEvent e) {
                wave.setText("Waved");
                return true;
            }
        });
        wave.setOnTouchListener((v, e) -> {
            if (e.getAction() == MotionEvent.ACTION_UP) {
                v.performClick();
            }
            return taps.onTouchEvent(e);
        });

        TextView greeting = findViewById(R.id.greeting);
        ((EditText) findViewById(R.id.name)).addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable s) {
                greeting.setText(s.length() == 0 ? "" : "Hello, " + s);
            }
        });
    }
}
