//! Composants, ressources et liens entre entités.

use proc_macro2::TokenStream as Code;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Error, Field, Fields, LitStr, Member, Path, Result, Type};

use crate::implement;

/// Moments où une fonction peut être appelée, dans l'ordre de la vie d'un composant.
const HOOKS: [&str; 5] = [
    "on_add",
    "on_insert",
    "on_discard",
    "on_remove",
    "on_despawn",
];

/// Réglages lus dans `#[component(…)]`.
#[derive(Default)]
struct Options {
    /// Fonction de chaque moment de [`HOOKS`].
    hooks: [Option<Path>; HOOKS.len()],
    immutable: bool,
    summary_tick: bool,
    sparse: bool,
}

impl Options {
    fn read(input: &DeriveInput, resource: bool) -> Result<Self> {
        let mut options = Self {
            sparse: resource,
            ..Self::default()
        };
        for attribute in &input.attrs {
            if !attribute.path().is_ident("component") {
                continue;
            }
            attribute.parse_nested_meta(|meta| {
                if let Some(i) = HOOKS.iter().position(|h| meta.path.is_ident(h)) {
                    options.hooks[i] = Some(meta.value()?.parse()?);
                } else if meta.path.is_ident("immutable") {
                    options.immutable = true;
                } else if meta.path.is_ident("summary_tick") {
                    options.summary_tick = true;
                } else if meta.path.is_ident("storage") && !resource {
                    let kind = meta.value()?.parse::<LitStr>()?;
                    options.sparse = match kind.value().as_str() {
                        "Table" => false,
                        "SparseSet" => true,
                        other => {
                            return Err(Error::new(
                                kind.span(),
                                format!(
                                    "rangement « {other} » inconnu : \"Table\" ou \"SparseSet\""
                                ),
                            ));
                        }
                    };
                } else {
                    return Err(meta.error(format!(
                        "réglage inconnu ; réglages existants : {}, immutable, summary_tick{}",
                        HOOKS.join(", "),
                        if resource { "" } else { ", storage" }
                    )));
                }
                Ok(())
            })?;
        }
        if options.summary_tick && options.sparse {
            return Err(Error::new(
                input.ident.span(),
                "summary_tick demande le rangement \"Table\"",
            ));
        }
        Ok(options)
    }
}

/// Côté d'un lien entre entités.
enum Link<'a> {
    /// Désigne une entité.
    From {
        field: (Member, &'a Field),
        target: Type,
    },
    /// Liste les entités qui le désignent.
    To {
        field: (Member, &'a Field),
        source: Type,
    },
}

impl<'a> Link<'a> {
    fn read(input: &'a DeriveInput) -> Result<Option<Self>> {
        let mut link = None;
        for attribute in &input.attrs {
            let (key, is_source) = if attribute.path().is_ident("relationship") {
                ("relationship_target", true)
            } else if attribute.path().is_ident("relationship_target") {
                ("relationship", false)
            } else {
                continue;
            };
            let mut other = None;
            attribute.parse_nested_meta(|meta| {
                if !meta.path.is_ident(key) {
                    return Err(meta.error(format!("réglage inconnu ; seul existe : {key} = Type")));
                }
                other = Some(meta.value()?.parse()?);
                Ok(())
            })?;
            let other = other
                .ok_or_else(|| Error::new(attribute.span(), format!("il manque {key} = Type")))?;
            if link.is_some() {
                return Err(Error::new(attribute.span(), "un seul lien par composant"));
            }
            let field = only_field(input)?;
            link = Some(if is_source {
                Self::From {
                    field,
                    target: other,
                }
            } else {
                Self::To {
                    field,
                    source: other,
                }
            });
        }
        Ok(link)
    }

    fn member(&self) -> &Member {
        match self {
            Self::From { field, .. } | Self::To { field, .. } => &field.0,
        }
    }

    /// `impl` du trait de lien.
    fn implementation(&self, input: &DeriveInput) -> Code {
        let (path, body) = match self {
            Self::From {
                field: (member, _),
                target,
            } => (
                quote!(::se_ecs::relationship::Relationship),
                quote! {
                    type RelationshipTarget = #target;

                    #[inline(always)]
                    fn get(&self) -> ::se_ecs::entity::Entity {
                        self.#member
                    }

                    #[inline]
                    fn from(entity: ::se_ecs::entity::Entity) -> Self {
                        Self { #member: entity }
                    }

                    #[inline]
                    fn set_risky(&mut self, entity: ::se_ecs::entity::Entity) {
                        self.#member = entity;
                    }
                },
            ),
            Self::To {
                field: (member, field),
                source,
            } => {
                let collection = &field.ty;
                (
                    quote!(::se_ecs::relationship::RelationshipTarget),
                    quote! {
                        const LINKED_SPAWN: bool = false;
                        type Relationship = #source;
                        type Collection = #collection;

                        #[inline]
                        fn collection(&self) -> &Self::Collection {
                            &self.#member
                        }

                        #[inline]
                        fn collection_mut_risky(&mut self) -> &mut Self::Collection {
                            &mut self.#member
                        }

                        #[inline]
                        fn from_collection_risky(collection: Self::Collection) -> Self {
                            Self { #member: collection }
                        }
                    },
                )
            }
        };
        implement(input, &path, &body)
    }

    /// Fonctions que le lien ajoute à celles du composant, dans l'ordre de [`HOOKS`].
    fn hooks(&self) -> [Option<Code>; HOOKS.len()] {
        let from = quote!(<Self as ::se_ecs::relationship::Relationship>);
        let to = quote!(<Self as ::se_ecs::relationship::RelationshipTarget>);
        match self {
            Self::From { .. } => [
                None,
                Some(quote!(#from::on_insert)),
                Some(quote!(#from::on_discard)),
                None,
                None,
            ],
            Self::To { .. } => [None, None, Some(quote!(#to::on_discard)), None, None],
        }
    }

    fn accessor(&self) -> Code {
        let accessor = quote!(::se_ecs::relationship::ComponentRelationshipAccessor::<Self>);
        match self {
            Self::From {
                field: (member, _), ..
            } => quote! {
                // SAFETY : décalage du champ `Entity`, donné par `offset_of!`.
                unsafe { #accessor::relationship(::core::mem::offset_of!(Self, #member)) }
            },
            Self::To { .. } => quote!(#accessor::relationship_target()),
        }
    }
}

/// Unique champ du type, qui porte le lien.
fn only_field(input: &DeriveInput) -> Result<(Member, &Field)> {
    let wrong = || {
        Error::new(
            input.ident.span(),
            "un lien entre entités est une structure à un seul champ",
        )
    };
    let Data::Struct(data) = &input.data else {
        return Err(wrong());
    };
    let field = match &data.fields {
        Fields::Named(f) if f.named.len() == 1 => f.named.first(),
        Fields::Unnamed(f) if f.unnamed.len() == 1 => f.unnamed.first(),
        _ => None,
    }
    .ok_or_else(wrong)?;
    let member = field.ident.clone().map_or(Member::from(0), Member::Named);
    Ok((member, field))
}

pub(crate) fn component(input: &DeriveInput) -> Result<Code> {
    let options = Options::read(input, false)?;
    let link = Link::read(input)?;
    if let Some(Link::To {
        field: (_, field), ..
    }) = &link
        && !matches!(field.vis, syn::Visibility::Inherited)
    {
        return Err(Error::new(
            field.span(),
            "la liste d'un lien reste privée : la modifier à la main casserait le lien",
        ));
    }
    let component = implement_component(input, &options, link.as_ref(), &Code::new());
    let link = link.map(|l| l.implementation(input));
    Ok(quote!(#component #link))
}

pub(crate) fn resource(input: &DeriveInput) -> Result<Code> {
    let options = Options::read(input, true)?;
    // Une ressource est une entité à elle seule : `IsResource` la désigne.
    let marker = quote! {
        let id = match required.components_registrator().component_id::<Self>() {
            ::core::option::Option::Some(id) => id,
            ::core::option::Option::None => {
                required.components_registrator().register_component::<Self>()
            }
        };
        required.register_required::<::se_ecs::resource::IsResource>(move || {
            ::se_ecs::resource::IsResource::new(id)
        });
    };
    let component = implement_component(input, &options, None, &marker);
    let resource = implement(input, &quote!(::se_ecs::resource::Resource), &Code::new());
    Ok(quote!(#component #resource))
}

fn implement_component(
    input: &DeriveInput,
    options: &Options,
    link: Option<&Link<'_>>,
    required: &Code,
) -> Code {
    let storage = if options.sparse {
        quote!(SparseSet)
    } else {
        quote!(Table)
    };
    let mutability = if options.immutable || matches!(link, Some(Link::From { .. })) {
        quote!(Immutable)
    } else {
        quote!(Mutable)
    };
    let summary = options.summary_tick.then(|| {
        quote!(
            const HAS_SUMMARY_TICK: bool = true;
        )
    });
    let link_hooks = link.map(Link::hooks).unwrap_or_default();
    let hooks =
        HOOKS
            .iter()
            .zip(&options.hooks)
            .zip(link_hooks)
            .filter_map(|((name, own), linked)| {
                let own = own.as_ref().map(|p| quote!(#p));
                let call = match (own, linked) {
                    (None, None) => return None,
                    (Some(one), None) | (None, Some(one)) => one,
                    (Some(own), Some(linked)) => quote! {
                        |mut world: ::se_ecs::world::DeferredWorld,
                         context: ::se_ecs::lifecycle::HookContext| {
                            #own(world.reborrow(), context.clone());
                            #linked(world.reborrow(), context.clone());
                        }
                    },
                };
                let name = format_ident!("{name}");
                Some(quote! {
                    fn #name() -> ::core::option::Option<::se_ecs::lifecycle::ComponentHook> {
                        ::core::option::Option::Some(#call)
                    }
                })
            });
    // Copie par `Clone` si le type l'a, sinon le comportement par défaut : le compilateur
    // choisit la première impl qui convient, du plus de `&` au moins.
    let clone_behavior = if link.is_some() {
        quote! {
            use ::se_ecs::relationship::{
                RelationshipCloneBehaviorBase, RelationshipCloneBehaviorViaClone,
                RelationshipCloneBehaviorViaReflect, RelationshipTargetCloneBehaviorHierarchy,
                RelationshipTargetCloneBehaviorViaClone, RelationshipTargetCloneBehaviorViaReflect,
            };
            (&&&&&&&::se_ecs::relationship::RelationshipCloneBehaviorSpecialization::<Self>::default())
                .default_clone_behavior()
        }
    } else {
        quote! {
            use ::se_ecs::component::{DefaultCloneBehaviorBase, DefaultCloneBehaviorViaClone};
            (&&&::se_ecs::component::DefaultCloneBehaviorSpecialization::<Self>::default())
                .default_clone_behavior()
        }
    };
    let map_entities = link.map(Link::member).map(|member| {
        quote! {
            fn map_entities<M: ::se_ecs::entity::EntityMapper>(this: &mut Self, mapper: &mut M) {
                ::se_ecs::entity::MapEntities::map_entities(&mut this.#member, mapper);
            }
        }
    });
    let accessor = link.map(Link::accessor).map(|accessor| {
        quote! {
            fn relationship_accessor() -> ::core::option::Option<
                ::se_ecs::relationship::ComponentRelationshipAccessor<Self>,
            > {
                ::core::option::Option::Some(#accessor)
            }
        }
    });
    let required = (!required.is_empty()).then(|| {
        quote! {
            fn register_required_components(
                _: ::se_ecs::component::ComponentId,
                required: &mut ::se_ecs::component::RequiredComponentsRegistrator,
            ) {
                #required
            }
        }
    });
    let body = quote! {
        const STORAGE_TYPE: ::se_ecs::component::StorageType =
            ::se_ecs::component::StorageType::#storage;
        type Mutability = ::se_ecs::component::#mutability;
        #summary
        #required
        #(#hooks)*
        fn clone_behavior() -> ::se_ecs::component::ComponentCloneBehavior {
            #clone_behavior
        }
        #map_entities
        #accessor
    };
    implement(input, &quote!(::se_ecs::component::Component), &body)
}
