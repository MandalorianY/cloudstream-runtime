package app.cloudstream;

/** Original bytecode fixtures: field ownership, primitive defaults, and execution bounds. */
public final class RuntimeFixture {
    public static final class Titles extends java.util.ArrayList<String> {}

    public static final class MediaMetadata {
        private final String name;
        private final int year;

        public MediaMetadata(String name, int year) {
            this.name = name;
            this.year = year;
        }
    }

    public static final class AnnotatedMetadata {
        private String originalTitle;

        @com.fasterxml.jackson.annotation.JsonProperty("original_title")
        public String getOriginalTitle() {
            return originalTitle;
        }
    }

    public static final class MetadataEnvelope {
        private AnnotatedMetadata metadata;
    }

    public static Object missingMetadata() { return null; }

    private static double unsetDouble;
    private static float unsetFloat;
    private static long unsetLong;
    private static int unsetInt;
    private static Object unsetObject;
    public static boolean staticDefaults() {
        return unsetDouble == 0.0 && unsetFloat == 0.0f && unsetLong == 0L && unsetInt == 0 &&
            unsetObject == null;
    }
    static class Parent {
        int value = 11;
        int untouched;
    }
    static final class Child extends Parent {
        int value = 29;
    }
    public static int fields() {
        Child child = new Child();
        return ((Parent)child).value * 100 + child.value + child.untouched;
    }
    public static int longShift() {
        long value = 0x7000000000000000L;
        return (int)(value >>> 33);
    }
    public static int loopForever() {
        int value = 0;
        while (true) {
            value++;
        }
    }
    public static String greeting(String name) { return "Hello " + name; }
    public static String wideCallback(double x, double y, long timestamp, String frame) {
        if (x != 1.25 || y != 2.5 || timestamp != 1234567890123L)
            return "misaligned";
        return frame;
    }
    public String instanceWideCallback(double value, String frame) {
        return value == 3.5 ? frame : "misaligned";
    }
    public static boolean positiveDouble(double value) { return value > 0.0 && value < 1000.0; }
    public static boolean positiveFloat(float value) { return value > 0.0f && value < 1000.0f; }
    public static double doubleArithmetic(double value) {
        return (value % 1.0 + 2.5) * 4.0 - value / 2.0;
    }
    public static float floatArithmetic(float value) {
        return (value % 1.0f + 2.5f) * 4.0f - value / 2.0f;
    }
    public static double doubleTwoAddress(double left, double right) {
        left %= right;
        left += right;
        left *= right;
        left /= right;
        left -= right;
        return left;
    }
    public static float floatTwoAddress(float left, float right) {
        left %= right;
        left += right;
        left *= right;
        left /= right;
        left -= right;
        return left;
    }
    public static double constantDoubleNegation(boolean first) {
        double value = first ? 1.25 : 2.5;
        return -value;
    }
    public static float constantFloatNegation(boolean first) {
        float value = first ? 1.25f : 2.5f;
        return -value;
    }
    public static int constantDoubleConversion(boolean first) {
        double value = first ? 1.25 : 2.5;
        return (int)value;
    }
    public static long constantFloatConversion(boolean first) {
        float value = first ? 1.25f : 2.5f;
        return (long)value;
    }
}
