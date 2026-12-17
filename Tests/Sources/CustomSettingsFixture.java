package app.cloudstream;

import android.app.AlertDialog;
import android.content.Context;
import android.content.SharedPreferences;
import android.view.LayoutInflater;
import android.view.View;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.Spinner;
import com.lagradost.cloudstream3.plugins.Plugin;

/** Original guest code: controls, nested dialogs, validation and storage run inside the VM. */
public final class CustomSettingsFixture extends Plugin {
    @Override
    public void load(Context context) {
        registerMainAPI(
            new GenericSettingsFixture.Provider("Custom settings", "https://settings.example"));
        setOpenSettings(new kotlin.jvm.functions.Function1() {
            public Object invoke(Object input) {
                show((Context)input);
                return null;
            }
        });
    }
    private void show(final Context context) {
        final SharedPreferences preferences = context.getSharedPreferences("custom.controls", 0);
        int layoutID =
            context.getResources().getIdentifier("settings", "layout", "app.cloudstream.fixture");
        LinearLayout layout = (LinearLayout)LayoutInflater.from(context).inflate(
            context.getResources().getLayout(layoutID), null);
        final CheckBox toggle = new CheckBox(context);
        toggle.setText("Enabled");
        toggle.setChecked(preferences.getBoolean("enabled", true));
        toggle.setOnCheckedChangeListener(
            (button, checked) -> preferences.edit().putBoolean("enabled", checked).apply());
        layout.addView(toggle);
        Button edit = new Button(context);
        edit.setText("Edit address");
        edit.setOnClickListener(view -> {
            final EditText text = new EditText(context);
            text.setHint("https://example.com");
            text.setText(preferences.getString("address", "https://default.example"));
            final AlertDialog dialog =
                new AlertDialog.Builder(context)
                    .setTitle("Address")
                    .setView(text)
                    .setPositiveButton("Save", null)
                    .setNegativeButton(android.R.string.cancel, null)
                    .setNeutralButton("Reset",
                                      (d, which) -> preferences.edit().remove("address").apply())
                    .show();
            dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(v -> {
                String value = text.getText().toString();
                if (!value.startsWith("https://")) {
                    text.setError("Use HTTPS");
                    return;
                }
                preferences.edit().putString("address", value).apply();
                dialog.dismiss();
            });
        });
        layout.addView(edit);
        Button choice = new Button(context);
        choice.setText("Choose quality");
        choice.setOnClickListener(
            view
            -> new AlertDialog.Builder(context)
                   .setTitle("Quality")
                   .setSingleChoiceItems(new CharSequence[] {"Auto", "High"},
                                         preferences.getInt("quality", 0),
                                         (dialog, index) -> {
                                             preferences.edit().putInt("quality", index).apply();
                                             dialog.dismiss();
                                         })
                   .show());
        layout.addView(choice);
        Spinner playback = new Spinner(context);
        ArrayAdapter<String> modes =
            new ArrayAdapter<>(context, android.R.layout.simple_spinner_item,
                               new String[] {"Balanced", "Data saver", "Best quality"});
        modes.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
        playback.setAdapter(modes);
        playback.setPrompt("Playback quality");
        playback.setSelection(preferences.getInt("playback", 0));
        playback.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View row, int position, long id) {
                if (parent.getSelectedItemPosition() != position || row == null || id != position) {
                    throw new AssertionError("selection state");
                }
                preferences.edit()
                    .putString("preview", playback.getSelectedItem().toString())
                    .apply();
            }
            @Override
            public void onNothingSelected(AdapterView<?> parent) {}
        });
        layout.addView(playback);
        Button save = new Button(context);
        save.setText("Save playback quality");
        save.setOnClickListener(
            v -> preferences.edit().putInt("playback", playback.getSelectedItemPosition()).apply());
        layout.addView(save);
        Button disabled = new Button(context);
        disabled.setText("Disabled");
        disabled.setEnabled(false);
        disabled.setOnClickListener(view -> { throw new AssertionError("disabled callback"); });
        layout.addView(disabled);
        new AlertDialog.Builder(context)
            .setTitle("Custom settings")
            .setView(layout)
            .setPositiveButton("Done", null)
            .show();
    }
    public static final class ConfigurablePlugin extends Plugin {
        @Override
        public void load(Context context) {
            SharedPreferences preferences = context.getSharedPreferences("configured.providers", 0);
            if (preferences.getBoolean("enabled", false)) {
                registerMainAPI(new GenericSettingsFixture.Provider("Configured source",
                                                                    "https://configured.example"));
            }
            setOpenSettings(new kotlin.jvm.functions.Function1() {
                public Object invoke(Object input) {
                    Context host = (Context)input;
                    CheckBox enabled = new CheckBox(host);
                    enabled.setText("Enable configured source");
                    enabled.setChecked(preferences.getBoolean("enabled", false));
                    enabled.setOnCheckedChangeListener(
                        (button,
                         checked) -> preferences.edit().putBoolean("enabled", checked).apply());
                    androidx.appcompat.app.AppCompatDialog dialog =
                        new androidx.appcompat.app.AppCompatDialog(host);
                    dialog.setContentView(enabled);
                    dialog.show();
                    return null;
                }
            });
        }
    }
    public static final class EmptyPlugin extends Plugin {
        @Override
        public void load(Context context) {}
    }
    public static final class DialogPlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(
                new GenericSettingsFixture.Provider("Dialog settings", "https://dialog.example"));
            setOpenSettings(new kotlin.jvm.functions.Function1() {
                public Object invoke(Object input) {
                    androidx.fragment.app.FragmentManager manager =
                        ((androidx.fragment.app.FragmentActivity)input).getSupportFragmentManager();
                    if (manager.findFragmentByTag("settings-form") == null)
                        new FormDialog().show(manager, "settings-form");
                    return null;
                }
            });
        }
    }
    public static final class FormDialog extends androidx.fragment.app.DialogFragment {
        private android.widget.TextView status;
        @Override
        public android.app.Dialog onCreateDialog(android.os.Bundle state) {
            Context context = requireContext();
            LinearLayout layout = new LinearLayout(context);
            status = new android.widget.TextView(context);
            status.setText("Waiting");
            layout.addView(status);
            EditText password = new EditText(context);
            password.setHint("Secret");
            password.setInputType(android.text.InputType.TYPE_CLASS_TEXT |
                                  android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD);
            password.setSaveEnabled(false);
            password.setNextFocusForwardId(123);
            password.setOnEditorActionListener((view, action, event) -> action == 6);
            layout.addView(password);
            final SharedPreferences preferences = context.getSharedPreferences("dialog.form", 0);
            CheckBox remember = new CheckBox(context);
            remember.setText("Remember choice");
            remember.setChecked(preferences.getBoolean("remember", false));
            remember.setOnCheckedChangeListener(
                (button, checked) -> preferences.edit().putBoolean("remember", checked).apply());
            layout.addView(remember);
            AlertDialog dialog = new AlertDialog.Builder(context)
                                     .setTitle("Generic dialog")
                                     .setView(layout)
                                     .setNegativeButton("Close", (value, which) -> dismiss())
                                     .create();
            dialog.setOnShowListener(value -> status.setText("Shown"));
            return dialog;
        }
        @Override
        public void onStart() {
            super.onStart();
            status.setText(status.getText().toString() + " and started");
        }
    }
}
