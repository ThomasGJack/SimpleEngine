//! `print` et `warn` : ils s'affichent dans la console des scripts, avec la ligne, même au
//! chargement du script, quand le reste de l'API n'est pas encore là. Ceux de Luau écrivaient
//! dans la sortie du programme, que personne ne voit.

use mlua::{Lua, Value, Variadic};

use crate::api::display;
use crate::log::{LogLevel, ScriptLogs};

/// Lignes écrites depuis la dernière récolte. Bornées : une boucle ne remplit pas la mémoire.
#[derive(Default)]
struct Printed(Vec<(LogLevel, String, Option<u32>, String)>);

const MAX_WAITING: usize = 2_000;

/// Remplace `print` et ajoute `warn` ; à appeler avant de geler les fonctions intégrées.
pub(crate) fn install(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(Printed::default());
    for (name, level) in [("print", LogLevel::Info), ("warn", LogLevel::Warn)] {
        let write = lua.create_function(move |lua, args: Variadic<Value>| {
            let text: Vec<String> = args.iter().map(display).collect();
            let (file, line) = lua
                .inspect_stack(1, |d| {
                    let file = d.source().short_src.map(|s| s.into_owned());
                    (file, d.current_line())
                })
                .unwrap_or_default();
            if let Some(mut printed) = lua.app_data_mut::<Printed>()
                && printed.0.len() < MAX_WAITING
            {
                printed.0.push((
                    level,
                    file.unwrap_or_default(),
                    line.and_then(|l| u32::try_from(l).ok()),
                    text.join(" "),
                ));
            }
            Ok(())
        })?;
        lua.globals().set(name, write)?;
    }
    Ok(())
}

/// Range dans la console ce qui a été écrit depuis le dernier appel.
pub(crate) fn collect(lua: &Lua, logs: &mut ScriptLogs) {
    let Some(mut printed) = lua.app_data_mut::<Printed>() else {
        return;
    };
    for (level, file, line, text) in printed.0.drain(..) {
        logs.push(level, &file, line, text);
    }
}
