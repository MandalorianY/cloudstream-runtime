package app.cloudstream;

import java.lang.annotation.Annotation;
import java.lang.annotation.Inherited;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;

public final class DeclaredAnnotationFixture {
    @Inherited
    @Retention(RetentionPolicy.RUNTIME)
    public @interface Mark { String value(); }

    @Retention(RetentionPolicy.CLASS)
    public @interface Hidden {}

    @Retention(RetentionPolicy.RUNTIME)
    public @interface AlsoVisible {}

    @Mark("parent")
    public static class Parent {}

    @AlsoVisible @Hidden
    public static class Child extends Parent {}

    private final Class<?> constructorLocal;
    @Mark("constructor")
    private DeclaredAnnotationFixture() {
        class Local {}
        constructorLocal = Local.class;
    }

    @Mark("method") @Hidden
    private static Class<?> methodLocal(int unused) {
        class Local {}
        return Local.class;
    }

    @Mark("field") @Hidden
    public static int annotatedField;

    public static boolean run() throws ReflectiveOperationException {
        java.lang.reflect.Field field = DeclaredAnnotationFixture.class.getField("annotatedField");
        if (field.getDeclaringClass() != DeclaredAnnotationFixture.class) return false;
        Annotation[] fields = field.getDeclaredAnnotations();
        if (fields.length != 1 || field.getAnnotations().length != fields.length
                || fields[0].annotationType() != Mark.class
                || !((Mark) fields[0]).value().equals("field")) return false;
        if (!Mark.class.isAnnotation() || Parent.class.isAnnotation() || int.class.isAnnotation()) return false;
        Class<?> local = methodLocal(0);
        java.lang.reflect.Method method = local.getEnclosingMethod();
        Class<?> inConstructor = new DeclaredAnnotationFixture().constructorLocal;
        if (method == null || !method.getName().equals("methodLocal")
                || method.getParameterTypes()[0] != int.class
                || method.isSynthetic() || method.isBridge()
                || method.getDeclaredAnnotations().length != 1
                || !((Mark) method.getDeclaredAnnotations()[0]).value().equals("method")
                || local.getEnclosingConstructor() != null
                || inConstructor.getEnclosingMethod() != null
                || inConstructor.getEnclosingConstructor() == null
                || !((Mark) inConstructor.getEnclosingConstructor().getDeclaredAnnotations()[0]).value().equals("constructor")
                || Child.class.getEnclosingMethod() != null
                || local.getEnclosingClass() != DeclaredAnnotationFixture.class
                || Child.class.getEnclosingClass() != DeclaredAnnotationFixture.class
                || DeclaredAnnotationFixture.class.getEnclosingClass() != null) return false;
        Object raw = Parent.class.getDeclaredAnnotations();
        if (((Object[]) raw).length != 1) return false;
        Annotation[] annotations = (Annotation[]) raw;
        if (annotations.length != 1 || annotations[0].annotationType() != Mark.class
                || !((Mark) annotations[0]).value().equals("parent")) return false;
        annotations[0] = null;
        Annotation[] child = Child.class.getDeclaredAnnotations();
        return Parent.class.getDeclaredAnnotations()[0] != null
                && child.length == 1 && child[0].annotationType() == AlsoVisible.class
                && int.class.getDeclaredAnnotations().length == 0
                && Child[].class.getDeclaredAnnotations().length == 0;
    }
}
