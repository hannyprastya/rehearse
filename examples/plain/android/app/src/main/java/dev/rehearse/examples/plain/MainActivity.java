package dev.rehearse.examples.plain;

import android.app.Activity;
import android.os.Bundle;
import android.widget.EditText;
import android.widget.TextView;

/** A sign-in screen in plain Java: a PIN field, a button and a line that answers. */
public class MainActivity extends Activity {
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        setContentView(R.layout.main);
        EditText pin = findViewById(R.id.pin);
        TextView answer = findViewById(R.id.answer);
        findViewById(R.id.signIn).setOnClickListener(v ->
            answer.setText("1234".equals(pin.getText().toString()) ? "Welcome back" : "Wrong PIN"));
    }
}
