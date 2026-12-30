//! What the F1 menu says in English alone, in Spanish: put in where the words are drawn.
use std::borrow::Cow;

const WORDS: &[(&str, &str)] = &[
    ("Upscaling quality", "Calidad del escalador"),
    ("High cost", "Coste alto"),
    ("Medium cost", "Coste medio"),
    ("Low cost", "Coste bajo"),
    ("More actions", "Más acciones"),
    ("Close", "Cerrar"),
    ("Save changes", "Guardar cambios"),
    ("Tools", "Herramientas"),
    ("Expert mode", "Modo experto"),
    ("Expert", "Experto"),
    ("Save options", "Opciones de guardado"),
    ("Profile", "Perfil"),
    ("Live scene    •    Hold V for fullscreen", "En directo    •    Mantén V: pantalla completa"),
    ("Live scene    •    Hold L3 for fullscreen", "En directo    •    Mantén L3: pantalla completa"),
    ("Open the settings advisor, profiles, history and other tools.", "Abre el asistente de ajustes, los perfiles, el historial y otras herramientas."),
    ("Return to the game.", "Vuelve al juego."),
    ("Show every setting, or only the main ones. Search always finds every setting.", "Muestra todos los ajustes o solo los principales. La búsqueda los encuentra siempre todos."),
    ("Save and restart the game, or save and close it.", "Guarda y reinicia el juego, o guarda y ciérralo."),
    ("Switch to another player profile, or add one. Each profile has its own saves and settings.", "Cambia de perfil de jugador o añade uno. Cada perfil tiene sus partidas y sus ajustes."),
    ("Save current settings. Some changes require a restart.", "Guarda los ajustes actuales. Algunos cambios necesitan reiniciar."),
    ("Auto Optimize", "Optimización automática"),
    ("Choose a graphics goal or test which quality setting can hold 30 FPS.", "Elige un objetivo gráfico o prueba qué calidad mantiene 30 FPS."),
    ("Quick tools", "Herramientas rápidas"),
    ("Settings advisor", "Asistente de ajustes"),
    ("Profiles", "Perfiles"),
    ("Changed settings", "Ajustes cambiados"),
    ("About", "Acerca de"),
    ("Best quality at stable 30 FPS", "Mejor calidad a 30 FPS estables"),
    ("Maximum FPS", "Máximos FPS"),
    ("Balanced", "Equilibrado"),
    ("Maximum quality", "Máxima calidad"),
    ("Native quality", "Calidad nativa"),
    ("Low latency", "Baja latencia"),
    ("Best quality at stable 60 FPS", "Mejor calidad a 60 FPS estables"),
    ("Choose a goal", "Elige un objetivo"),
    ("Pin or unpin selected setting", "Fijar o soltar el ajuste elegido"),
    ("Revert selected setting", "Deshacer el ajuste elegido"),
    ("Opening value", "Valor de antes"),
    ("Reset selected section", "Restablecer la sección"),
    ("Defaults", "Por defecto"),
    ("Review", "Revisar"),
    ("Settings profiles", "Perfiles de ajustes"),
    ("Manage", "Gestionar"),
    ("Menu scale", "Tamaño del menú"),
    ("Original toolbar", "Barra original"),
    ("Return to settings", "Volver a los ajustes"),
    ("Back", "Atrás"),
    ("Run benchmark", "Hacer la prueba"),
    ("Apply now", "Aplicar ya"),
    ("Active slot", "Hueco activo"),
    ("Save current settings", "Guardar los ajustes actuales"),
    ("Save", "Guardar"),
    ("Load this slot", "Cargar este hueco"),
    ("Load", "Cargar"),
    ("Rename this slot", "Cambiar el nombre"),
    ("Type name", "Escribe el nombre"),
    ("Duplicate to next slot", "Copiar al hueco siguiente"),
    ("Restore session backup", "Recuperar la copia de la sesión"),
    ("Restore", "Recuperar"),
    ("Import settings", "Importar ajustes"),
    ("Choose file", "Elegir archivo"),
    ("Export settings", "Exportar ajustes"),
    ("Save file", "Guardar archivo"),
    ("Restore earlier session", "Recuperar la sesión anterior"),
    ("Profile name", "Nombre del perfil"),
    ("No changes since first opening F1", "Sin cambios desde que abriste F1"),
    ("Change undone", "Cambio deshecho"),
    ("Change restored", "Cambio rehecho"),
    ("No further changes in this session", "No hay más cambios en esta sesión"),
    ("Select a graphics setting first", "Elige antes un ajuste gráfico"),
    ("Select again to confirm, or Back to cancel", "Elige otra vez para confirmar, o Atrás para cancelar"),
    ("No saved settings here yet", "Aquí aún no hay ajustes guardados"),
    ("Settings saved", "Ajustes guardados"),
    ("Restored opening value", "Valor anterior recuperado"),
    ("Opening values are shown. Select one to restore it without changing other settings.", "Se ven los valores de antes. Elige uno para recuperarlo sin tocar los demás."),
    ("Type letters, spaces or numbers. Enter saves. Esc cancels.", "Escribe letras, espacios o números. Enter guarda. Esc cancela."),
];

/// `text` as it is shown: only whole texts of [`WORDS`] are others in Spanish.
pub(super) fn shown(text: &str) -> Cow<'_, str> {
    if !crate::panels::f1::base::core::i18n::language().starts_with("es") {
        return Cow::Borrowed(text);
    }
    in_spanish(text).map_or(Cow::Borrowed(text), Cow::Borrowed)
}

fn in_spanish(text: &str) -> Option<&'static str> {
    WORDS.iter().find(|w| w.0 == text).map(|w| w.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_texts_alone_are_others() {
        assert_eq!((in_spanish("Close"), in_spanish("Close the game")), (Some("Cerrar"), None));
        assert!(WORDS.iter().enumerate().all(|(i, w)| !w.1.is_empty() && WORDS[..i].iter().all(|v| v.0 != w.0)));
    }
}
