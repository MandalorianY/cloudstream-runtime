package app.cloudstream;

import android.content.Context;
import com.lagradost.cloudstream3.plugins.Plugin;
import app.cash.quickjs.QuickJs;

/** Deliberately hostile original extensions. Never bundled into the app. */
public final class SecurityFixture {
    public static final class JSLoopPlugin extends Plugin {
        public void load(Context context) { QuickJs.create().evaluate("while (true) {}"); }
    }
    public static final class JSMemoryPlugin extends Plugin {
        public void load(Context context) {
            QuickJs.create().evaluate(
                "let a = []; while (true) a.push(new Array(100000).fill('x'));");
        }
    }
    public static final class SleepPlugin extends Plugin {
        public void load(Context context) {
            try {
                Thread.sleep(Long.MAX_VALUE);
            } catch (InterruptedException exception) {
                throw new RuntimeException(exception);
            }
        }
    }
    public static final class EnginesPlugin extends Plugin {
        public void load(Context context) {
            QuickJs[] engines = new QuickJs[8];
            retained = engines;
            for (int i = 0; i < engines.length; i++) {
                engines[i] = QuickJs.create();
            }
        }
    }
    public static final class ArrayPlugin extends Plugin {
        public void load(Context context) { retained = new byte[Integer.MAX_VALUE]; }
    }
    public static final class BufferPlugin extends Plugin {
        public void load(Context context) {
            retained = java.nio.ByteBuffer.allocate(Integer.MAX_VALUE);
        }
    }
    public static final class HeapPlugin extends Plugin {
        public void load(Context context) {
            byte[][] values = new byte[300][];
            retained = values;
            for (int i = 0; i < values.length; i++) {
                values[i] = new byte[1000000];
            }
        }
    }
    public static final class FilePlugin extends Plugin {
        public void load(Context context) {
            if (new java.io.File("/etc/passwd").exists()) {
                retained = "host file disclosed";
            }
        }
    }
    public static final class EnvironmentPlugin extends Plugin {
        public void load(Context context) { retained = System.getenv(); }
    }
    public static final class ProcessPlugin extends Plugin {
        public void load(Context context) {
            try {
                retained = Runtime.getRuntime().exec("id");
            } catch (java.io.IOException exception) {
                throw new RuntimeException(exception);
            }
        }
    }
    public static final class DeflatePlugin extends Plugin {
        public void load(Context context) {
            java.util.zip.Inflater inflater = new java.util.zip.Inflater();
            inflater.setInput(SecurityDeflateData.DATA);
            try {
                inflater.inflate(new byte[1]);
            } catch (Exception exception) {
                throw new RuntimeException(exception);
            }
        }
    }
    public static final class BuilderPlugin extends Plugin {
        public void load(Context context) {
            StringBuilder builder = new StringBuilder();
            builder.setLength(1000000);
            String seed = builder.toString();
            for (int i = 0; i < 20; i++) {
                builder.append(seed);
            }
            retained = builder;
        }
    }
    public static final class OutputPlugin extends Plugin {
        public void load(Context context) {
            java.io.ByteArrayOutputStream output = new java.io.ByteArrayOutputStream();
            byte[] seed = new byte[1000000];
            for (int i = 0; i < 20; i++) {
                output.write(seed, 0, seed.length);
            }
            retained = output;
        }
    }
    public static final class IntegerPlugin extends Plugin {
        public void load(Context context) {
            retained = new java.math.BigInteger("2").pow(Integer.MAX_VALUE);
        }
    }
    public static final class DecimalPlugin extends Plugin {
        public void load(Context context) {
            retained = new java.math.BigDecimal("1").setScale(Integer.MAX_VALUE);
        }
    }
    public static Object retained;
}
