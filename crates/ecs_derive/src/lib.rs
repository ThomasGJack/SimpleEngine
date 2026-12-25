//! `se_ecs_derive` — les dérivations de l'ECS de SimpleEngine (phase 218).
//!
//! `#[derive(Component)]`, `#[derive(Resource)]`… écrivent du code qui ne cite que `::se_ecs`.
//! Un crate du moteur n'a donc besoin que de `se_ecs` dans ses dépendances, quel que soit
//! l'ECS qui travaille derrière.
//!
//! Ne pas importer ce crate directement : `se_ecs` réexporte chaque dérivation à côté du trait
//! du même nom (`use se_ecs::component::Component;` apporte les deux).

mod component;

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Code;
use quote::quote;
use syn::{DeriveInput, parse_macro_input, parse_quote};

/// Rend le type utilisable comme composant d'une entité.
///
/// `#[component(…)]` accepte, séparés par des virgules :
///
/// - `on_add`, `on_insert`, `on_discard`, `on_remove`, `on_despawn` `= fonction` : fonction
///   `fn(DeferredWorld, HookContext)` appelée à ce moment ;
/// - `immutable` : la valeur ne change que par remplacement ;
/// - `summary_tick` : garde aussi la date du dernier changement de toute la colonne, pour
///   sauter d'un coup celles qui n'ont pas bougé ;
/// - `storage = "Table"` (défaut) ou `"SparseSet"` (ajouts et retraits fréquents).
///
/// Lien entre entités, sur un type à un seul champ : `#[relationship(relationship_target = T)]`
/// du côté qui désigne, `#[relationship_target(relationship = T)]` du côté désigné.
#[proc_macro_derive(Component, attributes(component, relationship, relationship_target))]
pub fn derive_component(input: TokenStream) -> TokenStream {
    finish(component::component(&parse_macro_input!(
        input as DeriveInput
    )))
}

/// Rend le type utilisable comme ressource : une seule valeur par monde.
///
/// `#[component(…)]` accepte les mêmes réglages que pour un composant, sauf `storage`.
#[proc_macro_derive(Resource, attributes(component))]
pub fn derive_resource(input: TokenStream) -> TokenStream {
    finish(component::resource(&parse_macro_input!(
        input as DeriveInput
    )))
}

/// Rend le type utilisable comme message, lu par les systèmes un peu plus tard.
#[proc_macro_derive(Message)]
pub fn derive_message(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    implement(&input, &quote!(::se_ecs::message::Message), &Code::new()).into()
}

/// Rend le type utilisable comme événement global, traité tout de suite par les observateurs.
#[proc_macro_derive(Event)]
pub fn derive_event(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let body = quote!(
        type Trigger<'a> = ::se_ecs::event::GlobalTrigger;
    );
    implement(&input, &quote!(::se_ecs::event::Event), &body).into()
}

/// Rend le type utilisable comme nom d'étape (`Schedule`).
///
/// Demande aussi `Clone`, `Debug`, `PartialEq`, `Eq` et `Hash`.
#[proc_macro_derive(ScheduleLabel)]
pub fn derive_schedule_label(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    label(&input, &quote!(::se_ecs::schedule::ScheduleLabel)).into()
}

/// Rend le type utilisable comme ensemble de systèmes, pour les ordonner entre eux.
///
/// Demande aussi `Clone`, `Debug`, `PartialEq`, `Eq` et `Hash`.
#[proc_macro_derive(SystemSet)]
pub fn derive_system_set(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    label(&input, &quote!(::se_ecs::schedule::SystemSet)).into()
}

fn finish(code: syn::Result<Code>) -> TokenStream {
    code.unwrap_or_else(|e| e.into_compile_error()).into()
}

/// `impl Trait for Type`, avec les bornes communes à tout ce qui vit dans le monde.
fn implement(input: &DeriveInput, path: &Code, body: &Code) -> Code {
    let mut generics = input.generics.clone();
    generics
        .make_where_clause()
        .predicates
        .push(parse_quote!(Self: ::core::marker::Send + ::core::marker::Sync + 'static));
    let name = &input.ident;
    let (params, args, bounds) = generics.split_for_impl();
    quote! {
        impl #params #path for #name #args #bounds { #body }
    }
}

fn label(input: &DeriveInput, path: &Code) -> Code {
    let body = quote! {
        fn dyn_clone(&self) -> ::std::boxed::Box<dyn #path> {
            ::std::boxed::Box::new(::core::clone::Clone::clone(self))
        }
    };
    implement(input, path, &body)
}

/// Dérivations de l'ECS dont le moteur ne se sert pas : un message plutôt qu'un code qui
/// chercherait un crate absent.
macro_rules! not_provided {
    ($($function:ident $name:ident : $instead:literal),+ $(,)?) => {$(
        #[doc = concat!("Pas fournie : ", $instead)]
        #[proc_macro_derive($name)]
        pub fn $function(_: TokenStream) -> TokenStream {
            let text = concat!(
                "#[derive(", stringify!($name), ")] n'existe pas dans se_ecs : ", $instead,
                ". Pour l'ajouter : crates/ecs_derive"
            );
            quote!(::core::compile_error!(#text);).into()
        }
    )+};
}

not_provided! {
    no_bundle Bundle: "écrire un n-uplet de composants, qui est déjà un Bundle",
    no_entity_event EntityEvent: "utiliser #[derive(Event)] avec un champ Entity",
    no_from_world FromWorld: "utiliser #[derive(Default)], ou écrire l'impl",
    no_map_entities MapEntities: "désigner les entités par leur EntityId",
    no_query_data QueryData: "écrire un n-uplet dans la requête",
    no_query_filter QueryFilter: "écrire un n-uplet de filtres, ou Or<(…)>",
    no_system_param SystemParam: "écrire les paramètres dans le système",
}
