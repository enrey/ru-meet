# Ru-Meet для Android

Слушает пересказы, которые Ru-Meet на компьютере отправил на Яндекс Диск. Решения: `docs/adr/0043-android-app.md`.

Нужны Android Studio и Android SDK. Из этой папки:

```
gradlew :core:test            проверка логики, без телефона
gradlew :app:assembleDebug    APK в app/build/outputs/apk/debug
```

На GitHub то же делает `.github/workflows/android.yml`: APK лежит в артефактах запуска.

Шрифт Source Sans 3: Adobe, лицензия SIL Open Font License 1.1.
