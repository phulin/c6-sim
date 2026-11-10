//! Public Civilopedia Gathering Storm roster; deterministic era/name order, not native draw order.
use super::*;
pub fn roster() -> &'static [PersonDef] {
    static ROSTER: std::sync::OnceLock<Vec<PersonDef>> = std::sync::OnceLock::new();
    ROSTER.get_or_init(|| {
        vec![
            PersonDef {
                id: "artemisia".into(),
                name: "Artemisia".into(),
                class: Class::Admiral,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "aryabhata".into(),
                name: "Aryabhata".into(),
                class: Class::Scientist,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "bhasa".into(),
                name: "Bhasa".into(),
                class: Class::Writer,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Works(vec![
                    ("The Madhyama Vyayoga".into(), WorkKind::Writing),
                    ("Pratima-nataka".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "boudica".into(),
                name: "Boudica".into(),
                class: Class::General,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "colaeus".into(),
                name: "Colaeus".into(),
                class: Class::Merchant,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "confucius".into(),
                name: "Confucius".into(),
                class: Class::Prophet,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "euclid".into(),
                name: "Euclid".into(),
                class: Class::Scientist,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Boost("mathematics".into()),
                limitations: vec![
                    "Random medieval Eureka omitted; fixed mathematics Eureka supported.".into(),
                ],
            },
            PersonDef {
                id: "gaius_duilius".into(),
                name: "Gaius Duilius".into(),
                class: Class::Admiral,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "hannibal_barca".into(),
                name: "Hannibal Barca".into(),
                class: Class::General,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "hanno_the_navigator".into(),
                name: "Hanno the Navigator".into(),
                class: Class::Admiral,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::NavalPromotion,
                limitations: vec![
                    "One free promotion represented as earned XP; naval aura omitted.".into(),
                ],
            },
            PersonDef {
                id: "homer".into(),
                name: "Homer".into(),
                class: Class::Writer,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Works(vec![
                    ("Iliad".into(), WorkKind::Writing),
                    ("Odyssey".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "hypatia".into(),
                name: "Hypatia".into(),
                class: Class::Scientist,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "john_the_baptist".into(),
                name: "John the Baptist".into(),
                class: Class::Prophet,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "laozi".into(),
                name: "Laozi".into(),
                class: Class::Prophet,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "marcus_licinius_crassus".into(),
                name: "Marcus Licinius Crassus".into(),
                class: Class::Merchant,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "ovid".into(),
                name: "Ovid".into(),
                class: Class::Writer,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Works(vec![
                    ("Metamorphoses".into(), WorkKind::Writing),
                    ("Heroides".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "qu_yuan".into(),
                name: "Qu Yuan".into(),
                class: Class::Writer,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Works(vec![
                    ("Chu Ci (Songs of Chu)".into(), WorkKind::Writing),
                    ("Lament for Ying".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "siddhartha_gautama".into(),
                name: "Siddhartha Gautama".into(),
                class: Class::Prophet,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "simon_peter".into(),
                name: "Simon Peter".into(),
                class: Class::Prophet,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "sun_tzu".into(),
                name: "Sun Tzu".into(),
                class: Class::General,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Works(vec![("The Art of War".into(), WorkKind::Writing)]),
                limitations: vec!["Military aura omitted.".into()],
            },
            PersonDef {
                id: "themistocles".into(),
                name: "Themistocles".into(),
                class: Class::Admiral,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "trung_trac".into(),
                name: "Trung Trac".into(),
                class: Class::General,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "valmiki".into(),
                name: "Valmiki".into(),
                class: Class::Writer,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Works(vec![
                    ("The Ramayana".into(), WorkKind::Writing),
                    ("Yoga Vasistha".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "zhang_heng".into(),
                name: "Zhang Heng".into(),
                class: Class::Scientist,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::Boosts(vec![
                    "celestial_navigation".into(),
                    "mathematics".into(),
                    "engineering".into(),
                ]),
                limitations: vec![],
            },
            PersonDef {
                id: "zhang_qian".into(),
                name: "Zhang Qian".into(),
                class: Class::Merchant,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::TradeCapacity(1),
                limitations: vec!["Foreign routes to target city bonus omitted.".into()],
            },
            PersonDef {
                id: "zoroaster".into(),
                name: "Zoroaster".into(),
                class: Class::Prophet,
                era: Era::Classical,
                cost: 6000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "abu_al_qasim_al_zahrawi".into(),
                name: "Abu al-Qasim al-Zahrawi".into(),
                class: Class::Scientist,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "adi_shankara".into(),
                name: "Adi Shankara".into(),
                class: Class::Prophet,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "aethelflaed".into(),
                name: "Æthelflæd".into(),
                class: Class::General,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "bi_sheng".into(),
                name: "Bi Sheng".into(),
                class: Class::Engineer,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "bodhidharma".into(),
                name: "Bodhidharma".into(),
                class: Class::Prophet,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "el_cid".into(),
                name: "El Cid".into(),
                class: Class::General,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "geoffrey_chaucer".into(),
                name: "Geoffrey Chaucer".into(),
                class: Class::Writer,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Works(vec![
                    ("The Canterbury Tales".into(), WorkKind::Writing),
                    ("Troilus and Criseyde".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "hildegard_of_bingen".into(),
                name: "Hildegard of Bingen".into(),
                class: Class::Scientist,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "himerios".into(),
                name: "Himerios".into(),
                class: Class::Admiral,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "ibn_fadlan".into(),
                name: "Ibn Fadlan".into(),
                class: Class::Merchant,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "imhotep".into(),
                name: "Imhotep".into(),
                class: Class::Engineer,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "irenaeus".into(),
                name: "Irenaeus".into(),
                class: Class::Prophet,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "irene_of_athens".into(),
                name: "Irene of Athens".into(),
                class: Class::Merchant,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "isidore_of_miletus".into(),
                name: "Isidore of Miletus".into(),
                class: Class::Engineer,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::WonderProduction(21500),
                limitations: vec!["Two charges; era scaling omitted.".into()],
            },
            PersonDef {
                id: "james_of_st_george".into(),
                name: "James of St. George".into(),
                class: Class::Engineer,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "leif_erikson".into(),
                name: "Leif Erikson".into(),
                class: Class::Admiral,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "li_bai".into(),
                name: "Li Bai".into(),
                class: Class::Writer,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Works(vec![
                    ("Drinking Alone by Moonlight".into(), WorkKind::Writing),
                    ("In the Mountains on a Summer Day".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "marco_polo".into(),
                name: "Marco Polo".into(),
                class: Class::Merchant,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "murasaki_shikibu".into(),
                name: "Murasaki Shikibu".into(),
                class: Class::Writer,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Works(vec![
                    ("The Diary of Lady Murasaki".into(), WorkKind::Writing),
                    ("The Tale of Genji".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "o_no_yasumaro".into(),
                name: "O no Yasumaro".into(),
                class: Class::Prophet,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "omar_khayyam".into(),
                name: "Omar Khayyam".into(),
                class: Class::Scientist,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "piero_de_bardi".into(),
                name: "Piero de' Bardi".into(),
                class: Class::Merchant,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "rajendra_chola".into(),
                name: "Rajendra Chola".into(),
                class: Class::Admiral,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "rumi".into(),
                name: "Rumi".into(),
                class: Class::Writer,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Works(vec![
                    ("Divani Shamsi Tabriz".into(), WorkKind::Writing),
                    ("Masnavi".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "songtsan_gampo".into(),
                name: "Songtsan Gampo".into(),
                class: Class::Prophet,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "timur".into(),
                name: "Timur".into(),
                class: Class::General,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "zheng_he".into(),
                name: "Zheng He".into(),
                class: Class::Admiral,
                era: Era::Medieval,
                cost: 12000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "ana_nzinga".into(),
                name: "Amina".into(),
                class: Class::General,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "andrey_rublev".into(),
                name: "Andrei Rublev".into(),
                class: Class::Artist,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    ("Annunciation".into(), WorkKind::Art(ArtKind::Unclassified)),
                    (
                        "Saviour in Glory".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                    ("Ascension".into(), WorkKind::Art(ArtKind::Unclassified)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "donatello".into(),
                name: "Donatello".into(),
                class: Class::Artist,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    ("St. Mark".into(), WorkKind::Art(ArtKind::Sculpture)),
                    (
                        "Equestrian statue of Gattamelata".into(),
                        WorkKind::Art(ArtKind::Sculpture),
                    ),
                    (
                        "Judith Slaying Holofernes".into(),
                        WorkKind::Art(ArtKind::Sculpture),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "emilie_du_chatelet".into(),
                name: "Emilie du Chatelet".into(),
                class: Class::Scientist,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "ferdinand_magellan".into(),
                name: "Ferdinand Magellan".into(),
                class: Class::Admiral,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "filippo_brunelleschi".into(),
                name: "Filippo Brunelleschi".into(),
                class: Class::Engineer,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::WonderProduction(31500),
                limitations: vec!["Two charges; era scaling omitted.".into()],
            },
            PersonDef {
                id: "francis_drake".into(),
                name: "Francis Drake".into(),
                class: Class::Admiral,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "francis_of_assisi".into(),
                name: "Francis of Assisi".into(),
                class: Class::Prophet,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "galileo_galilei".into(),
                name: "Galileo Galilei".into(),
                class: Class::Scientist,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "giovanni_de_medici".into(),
                name: "Giovanni de' Medici".into(),
                class: Class::Merchant,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "gustavus_adolphus".into(),
                name: "Gustavus Adolphus".into(),
                class: Class::General,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "haji_huud".into(),
                name: "Haji Huud".into(),
                class: Class::Prophet,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "hieronymus_bosch".into(),
                name: "Hieronymus Bosch".into(),
                class: Class::Artist,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    (
                        "The Garden of Earthly Delights".into(),
                        WorkKind::Art(ArtKind::Religious),
                    ),
                    (
                        "The Last Judgement".into(),
                        WorkKind::Art(ArtKind::Religious),
                    ),
                    (
                        "The Haywain Triptych".into(),
                        WorkKind::Art(ArtKind::Religious),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "ibn_khaldun".into(),
                name: "Ibn Khaldun".into(),
                class: Class::Scientist,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "isaac_newton".into(),
                name: "Isaac Newton".into(),
                class: Class::Scientist,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "jakob_fugger".into(),
                name: "Jakob Fugger".into(),
                class: Class::Merchant,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "joan_of_arc".into(),
                name: "Jeanne d'Arc".into(),
                class: Class::General,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "kamal_ud_din_behzad".into(),
                name: "Kamāl ud-Dīn Behzād".into(),
                class: Class::Artist,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    (
                        "Battleground of Timur and Egyptian King".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                    (
                        "Yusef and Zuleykha".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                    (
                        "Timur Granting Audience On The Occasion Of His Accession".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "leonardo_da_vinci".into(),
                name: "Leonardo da Vinci".into(),
                class: Class::Engineer,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "madhva_acharya".into(),
                name: "Madhva Acharya".into(),
                class: Class::Prophet,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "margaret_cavendish".into(),
                name: "Margaret Cavendish".into(),
                class: Class::Writer,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    ("The Blazing World".into(), WorkKind::Writing),
                    (
                        "Observations upon Experimental Philosophy".into(),
                        WorkKind::Writing,
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "marie_catherine_d_aulnoy".into(),
                name: "Marie-Catherine d'Aulnoy".into(),
                class: Class::Writer,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    ("Fair Goldilocks".into(), WorkKind::Writing),
                    ("The Dolphin".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "martin_luther".into(),
                name: "Martin Luther".into(),
                class: Class::Prophet,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "michelangelo".into(),
                name: "Michelangelo".into(),
                class: Class::Artist,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    (
                        "Sistine Chapel Ceiling".into(),
                        WorkKind::Art(ArtKind::Religious),
                    ),
                    ("David".into(), WorkKind::Art(ArtKind::Sculpture)),
                    ("Pietà".into(), WorkKind::Art(ArtKind::Religious)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "miguel_de_cervantes".into(),
                name: "Miguel de Cervantes".into(),
                class: Class::Writer,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    ("Don Quixote".into(), WorkKind::Writing),
                    (
                        "Novelas Ejemplares (Exemplary Novels)".into(),
                        WorkKind::Writing,
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "mimar_sinan".into(),
                name: "Mimar Sinan".into(),
                class: Class::Engineer,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "niccolo_machiavelli".into(),
                name: "Niccolò Machiavelli".into(),
                class: Class::Writer,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    ("Discourses on Livy".into(), WorkKind::Writing),
                    ("The Prince".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "raja_todar_mal".into(),
                name: "Raja Todar Mal".into(),
                class: Class::Merchant,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "santa_cruz".into(),
                name: "Santa Cruz".into(),
                class: Class::Admiral,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "thomas_aquinas".into(),
                name: "Thomas Aquinas".into(),
                class: Class::Prophet,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::FoundReligion,
                limitations: vec![
                    "Recruit spawns unit; founding requires religion command and explicit beliefs."
                        .into(),
                ],
            },
            PersonDef {
                id: "william_shakespeare".into(),
                name: "William Shakespeare".into(),
                class: Class::Writer,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Works(vec![
                    ("Romeo and Juliet".into(), WorkKind::Writing),
                    ("Hamlet".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "yi_sun_sin".into(),
                name: "Yi Sun-sin".into(),
                class: Class::Admiral,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "zhou_daguan".into(),
                name: "Zhou Daguan".into(),
                class: Class::Merchant,
                era: Era::Renaissance,
                cost: 24000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "ada_lovelace".into(),
                name: "Ada Lovelace".into(),
                class: Class::Engineer,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "adam_smith".into(),
                name: "Adam Smith".into(),
                class: Class::Merchant,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "alexander_pushkin".into(),
                name: "Alexander Pushkin".into(),
                class: Class::Writer,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Eugene Onegin".into(), WorkKind::Writing),
                    ("Boris Godunov".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "antonio_vivaldi".into(),
                name: "Antonio Vivaldi".into(),
                class: Class::Musician,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Four Seasons: Winter".into(), WorkKind::Music),
                    ("La Notte Concerto".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "charles_darwin".into(),
                name: "Charles Darwin".into(),
                class: Class::Scientist,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "ching_shih".into(),
                name: "Ching Shih".into(),
                class: Class::Admiral,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "dandara".into(),
                name: "Dandara".into(),
                class: Class::General,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "dimitrie_cantemir".into(),
                name: "Dimitrie Cantemir".into(),
                class: Class::Musician,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Peşrev Adjem Yegiahi".into(), WorkKind::Music),
                    ("Prince Of Moldavia".into(), WorkKind::Music),
                    ("Uzzusule Beresvan".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "dmitri_mendeleev".into(),
                name: "Dmitri Mendeleev".into(),
                class: Class::Scientist,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "edgar_allen_poe".into(),
                name: "Edgar Allan Poe".into(),
                class: Class::Writer,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("The Tell-Tale Heart".into(), WorkKind::Writing),
                    ("The Raven".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "el_greco".into(),
                name: "El Greco".into(),
                class: Class::Artist,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    (
                        "Adoration of the Magi".into(),
                        WorkKind::Art(ArtKind::Religious),
                    ),
                    (
                        "The Assumption of the Virgin".into(),
                        WorkKind::Art(ArtKind::Religious),
                    ),
                    ("View of Toledo".into(), WorkKind::Art(ArtKind::Landscape)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "gustave_eiffel".into(),
                name: "Gustave Eiffel".into(),
                class: Class::Engineer,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::WonderProduction(48000),
                limitations: vec!["Two charges; era scaling omitted.".into()],
            },
            PersonDef {
                id: "hasegawa_tohaku".into(),
                name: "Hasegawa Tōhaku".into(),
                class: Class::Artist,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Pine Trees".into(), WorkKind::Art(ArtKind::Landscape)),
                    ("Maple Tree".into(), WorkKind::Art(ArtKind::Landscape)),
                    (
                        "Birds and Flowers".into(),
                        WorkKind::Art(ArtKind::Landscape),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "horatio_nelson".into(),
                name: "Horatio Nelson".into(),
                class: Class::Admiral,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "james_watt".into(),
                name: "James Watt".into(),
                class: Class::Engineer,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "james_young".into(),
                name: "James Young".into(),
                class: Class::Scientist,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "jane_austen".into(),
                name: "Jane Austen".into(),
                class: Class::Writer,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Pride and Prejudice".into(), WorkKind::Writing),
                    ("Sense and Sensibility".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "johann_sebastian_bach".into(),
                name: "Johann Sebastian Bach".into(),
                class: Class::Musician,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("\"Little\" Fugue in G minor".into(), WorkKind::Music),
                    ("Cello Suite No. 1 in G Major".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "johann_wolfgang_von_goethe".into(),
                name: "Johann Wolfgang von Goethe".into(),
                class: Class::Writer,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Faust".into(), WorkKind::Writing),
                    ("The Sorrows of Young Werther".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "john_jacob_astor".into(),
                name: "John Jacob Astor".into(),
                class: Class::Merchant,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "john_spilsbury".into(),
                name: "John Spilsbury".into(),
                class: Class::Merchant,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "laskarina_bouboulina".into(),
                name: "Laskarina Bouboulina".into(),
                class: Class::Admiral,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "ludwig_van_beethoven".into(),
                name: "Ludwig van Beethoven".into(),
                class: Class::Musician,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Ode to Joy (Symphony #9)".into(), WorkKind::Music),
                    (
                        "Symphony #3 (Eroica Symphony) Mvt. 1".into(),
                        WorkKind::Music,
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "mary_shelley".into(),
                name: "Mary Shelley".into(),
                class: Class::Writer,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Frankenstein".into(), WorkKind::Writing),
                    ("The Last Man".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "napoleon_bonaparte".into(),
                name: "Napoleon Bonaparte".into(),
                class: Class::General,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "qiu_ying".into(),
                name: "Qiu Ying".into(),
                class: Class::Artist,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    (
                        "Spring Morning in the Han Palace".into(),
                        WorkKind::Art(ArtKind::Landscape),
                    ),
                    (
                        "Fishermen in Reclusion Among the Lotus Stream".into(),
                        WorkKind::Art(ArtKind::Landscape),
                    ),
                    ("Red Cliff".into(), WorkKind::Art(ArtKind::Landscape)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "rani_lakshmibai".into(),
                name: "Rani Lakshmibai".into(),
                class: Class::General,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "rembrandt_van_rijn".into(),
                name: "Rembrandt van Rijn".into(),
                class: Class::Artist,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Andries de Graeff".into(), WorkKind::Art(ArtKind::Portrait)),
                    ("Agatha Bas".into(), WorkKind::Art(ArtKind::Portrait)),
                    ("Abraham and Isaac".into(), WorkKind::Art(ArtKind::Portrait)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "simon_bolivar".into(),
                name: "José de San Martín".into(),
                class: Class::General,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "titian".into(),
                name: "Titian".into(),
                class: Class::Artist,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Assunta".into(), WorkKind::Art(ArtKind::Portrait)),
                    (
                        "Salome with the Head of John the Baptist".into(),
                        WorkKind::Art(ArtKind::Portrait),
                    ),
                    (
                        "Equestrian Portrait of Charles V".into(),
                        WorkKind::Art(ArtKind::Portrait),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "wolfgang_amadeus_mozart".into(),
                name: "Wolfgang Amadeus Mozart".into(),
                class: Class::Musician,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Eine Kleine Nachtmusik".into(), WorkKind::Music),
                    ("Symphony #40, Mvt. 1".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "yatsuhashi_kengyo".into(),
                name: "Yatsuhashi Kengyo".into(),
                class: Class::Musician,
                era: Era::Industrial,
                cost: 42000,
                ability: Ability::Works(vec![
                    ("Rokudan No Shirabe".into(), WorkKind::Music),
                    ("Hachidan No Shirabe".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "alan_turing".into(),
                name: "Alan Turing".into(),
                class: Class::Scientist,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "albert_einstein".into(),
                name: "Albert Einstein".into(),
                class: Class::Scientist,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "alfred_nobel".into(),
                name: "Alfred Nobel".into(),
                class: Class::Scientist,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "alvar_aalto".into(),
                name: "Alvar Aalto".into(),
                class: Class::Engineer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "angelica_kauffman".into(),
                name: "Angelica Kauffman".into(),
                class: Class::Artist,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    (
                        "Anna Maria Jenkins and Thomas Jenkins".into(),
                        WorkKind::Art(ArtKind::Portrait),
                    ),
                    (
                        "Portrait of Johann Joachim Winckelmann".into(),
                        WorkKind::Art(ArtKind::Portrait),
                    ),
                    (
                        "Sarah Harrop as a Muse".into(),
                        WorkKind::Art(ArtKind::Portrait),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "antonio_carlos_gomez".into(),
                name: "Antônio Carlos Gomes".into(),
                class: Class::Musician,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("Fosca - Mvt. 1 (Abertura)".into(), WorkKind::Music),
                    ("Alvorada".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "beatrix_potter".into(),
                name: "Beatrix Potter".into(),
                class: Class::Writer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("The Tale of Peter Rabbit".into(), WorkKind::Writing),
                    ("The Tailor of Gloucester".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "emily_dickinson".into(),
                name: "Emily Dickinson".into(),
                class: Class::Writer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("A Bird came down".into(), WorkKind::Writing),
                    ("Success is counted sweetest".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "f_scott_fitzgerald".into(),
                name: "F. Scott Fitzgerald".into(),
                class: Class::Writer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("This Side of Paradise".into(), WorkKind::Writing),
                    ("The Beautiful and Damned".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "franz_liszt".into(),
                name: "Franz Liszt".into(),
                class: Class::Musician,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("Transcendental Étude No. 9".into(), WorkKind::Music),
                    (
                        "Mephisto Waltz No. 1 \"The Dance in the Village Inn\"".into(),
                        WorkKind::Music,
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "franz_von_hipper".into(),
                name: "Franz von Hipper".into(),
                class: Class::Admiral,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "frederic_chopin".into(),
                name: "Frederic Chopin".into(),
                class: Class::Musician,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("Nocturne in E flat Major".into(), WorkKind::Music),
                    ("Valse Brillante Op. 18".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "james_joyce".into(),
                name: "James Joyce".into(),
                class: Class::Writer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("Ulysses".into(), WorkKind::Writing),
                    ("Dubliners".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "jang_seung_eop".into(),
                name: "Jang Seung-eop".into(),
                class: Class::Artist,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    (
                        "Samin munnyeondo".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                    ("Rooster".into(), WorkKind::Art(ArtKind::Unclassified)),
                    (
                        "Ssangma inmuldo".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "joaquim_marques_lisboa".into(),
                name: "Joaquim Marques Lisboa".into(),
                class: Class::Admiral,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "john_monash".into(),
                name: "John Monash".into(),
                class: Class::General,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "john_rockefeller".into(),
                name: "John Rockefeller".into(),
                class: Class::Merchant,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "katsushika_hokusai".into(),
                name: "Katsushika Hokusai".into(),
                class: Class::Artist,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    (
                        "The Great Wave off Kanagawa".into(),
                        WorkKind::Art(ArtKind::Landscape),
                    ),
                    (
                        "Lake Suwa in Shinano Province".into(),
                        WorkKind::Art(ArtKind::Landscape),
                    ),
                    (
                        "Fine Wind, Clear Morning".into(),
                        WorkKind::Art(ArtKind::Landscape),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "leo_tolstoy".into(),
                name: "Leo Tolstoy".into(),
                class: Class::Writer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("War and Peace".into(), WorkKind::Writing),
                    ("Anna Karenina".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "liu_tianhua".into(),
                name: "Liu Tianhua".into(),
                class: Class::Musician,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("Liáng Xiāo".into(), WorkKind::Music),
                    ("Kong Shan Niao Yu".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "marina_raskova".into(),
                name: "Marina Raskova".into(),
                class: Class::General,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "mark_twain".into(),
                name: "Mark Twain".into(),
                class: Class::Writer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("Adventures of Huckleberry Finn".into(), WorkKind::Writing),
                    ("The Adventures of Tom Sawyer".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "mary_katherine_goddard".into(),
                name: "Mary Katherine Goddard".into(),
                class: Class::Merchant,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "matthew_perry".into(),
                name: "Matthew Perry".into(),
                class: Class::Admiral,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "nikola_tesla".into(),
                name: "Nikola Tesla".into(),
                class: Class::Engineer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "peter_ilyich_tchaikovsky".into(),
                name: "Peter Ilyich Tchaikovsky".into(),
                class: Class::Musician,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("Romeo and Juliet Fantasy Overture".into(), WorkKind::Music),
                    ("Dance of the Little Swans".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "robert_goddard".into(),
                name: "Robert Goddard".into(),
                class: Class::Engineer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "samori_ture".into(),
                name: "Samori Touré".into(),
                class: Class::General,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "sarah_breedlove".into(),
                name: "Sarah Breedlove".into(),
                class: Class::Merchant,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "scott_joplin".into(),
                name: "Scott Joplin".into(),
                class: Class::Musician,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    ("The Entertainer".into(), WorkKind::Music),
                    ("Maple Leaf Rag".into(), WorkKind::Music),
                    ("The Easy Winners".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "shah_jahan".into(),
                name: "Shah Jahān".into(),
                class: Class::Engineer,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "sofonisba_anguissola".into(),
                name: "Sofonisba Anguissola".into(),
                class: Class::Artist,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Works(vec![
                    (
                        "Three Sisters Playing Chess".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                    (
                        "Philip II of Spain".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                    ("A Monk".into(), WorkKind::Art(ArtKind::Unclassified)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "stamford_raffles".into(),
                name: "Stamford Raffles".into(),
                class: Class::Merchant,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "togo_heihachiro".into(),
                name: "Togo Heihachiro".into(),
                class: Class::Admiral,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "tupac_amaru".into(),
                name: "Tupac Amaru".into(),
                class: Class::General,
                era: Era::Modern,
                cost: 66000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "antonin_dvorak".into(),
                name: "Antonin Dvorak".into(),
                class: Class::Musician,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    (
                        "New World Symphony (no. 9) - Mvt. 4".into(),
                        WorkKind::Music,
                    ),
                    (
                        "Serenade for Strings, Op. 22 - Mvt. 2".into(),
                        WorkKind::Music,
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "chester_nimitz".into(),
                name: "Chester Nimitz".into(),
                class: Class::Admiral,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "clara_schumann".into(),
                name: "Clara Schumann".into(),
                class: Class::Musician,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    ("Prelude and Fugue Op. 16, No. 3".into(), WorkKind::Music),
                    ("Toccatina in A minor".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "claude_monet".into(),
                name: "Claude Monet".into(),
                class: Class::Artist,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    ("Water Lilies".into(), WorkKind::Art(ArtKind::Landscape)),
                    (
                        "Impression, Sunrise".into(),
                        WorkKind::Art(ArtKind::Landscape),
                    ),
                    (
                        "Haystack at Giverny".into(),
                        WorkKind::Art(ArtKind::Landscape),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "douglas_macarthur".into(),
                name: "Douglas MacArthur".into(),
                class: Class::General,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "dwight_eisenhower".into(),
                name: "Dwight Eisenhower".into(),
                class: Class::General,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "edmonia_lewis".into(),
                name: "Edmonia Lewis".into(),
                class: Class::Artist,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    (
                        "The Death of Cleopatra".into(),
                        WorkKind::Art(ArtKind::Sculpture),
                    ),
                    (
                        "Marriage of Hiawatha and Minnehaha".into(),
                        WorkKind::Art(ArtKind::Sculpture),
                    ),
                    ("Hagar".into(), WorkKind::Art(ArtKind::Sculpture)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "erwin_schrodinger".into(),
                name: "Erwin Schrödinger".into(),
                class: Class::Scientist,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "georgy_zhukov".into(),
                name: "Georgy Zhukov".into(),
                class: Class::General,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "grace_hopper".into(),
                name: "Grace Hopper".into(),
                class: Class::Admiral,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "helena_rubinstein".into(),
                name: "Helena Rubinstein".into(),
                class: Class::Merchant,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "hg_wells".into(),
                name: "H.G. Wells".into(),
                class: Class::Writer,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    ("The War of the Worlds".into(), WorkKind::Writing),
                    ("The Time Machine".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "janaki_ammal".into(),
                name: "Janaki Ammal".into(),
                class: Class::Scientist,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "jane_drew".into(),
                name: "Jane Drew".into(),
                class: Class::Engineer,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "john_a_roebling".into(),
                name: "John Roebling".into(),
                class: Class::Engineer,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "juventino_rosas".into(),
                name: "Juventino Rosas".into(),
                class: Class::Musician,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    ("Sobre las olas".into(), WorkKind::Music),
                    ("Vals Carmen".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "levi_strauss".into(),
                name: "Levi Strauss".into(),
                class: Class::Merchant,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "liliuokalani".into(),
                name: "Lili'uokalani".into(),
                class: Class::Musician,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    ("Lili’uokalani’s Prayer".into(), WorkKind::Music),
                    ("Sanoe".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "margaret_mead".into(),
                name: "Margaret Mead".into(),
                class: Class::Scientist,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "marie_anne_collot".into(),
                name: "Marie-Anne Collot".into(),
                class: Class::Artist,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    (
                        "Portrait of Pierre-Étienne Falconet".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                    (
                        "Portrait of Catherine II".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                    (
                        "Portrait of Marie Cathcart".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "mary_leakey".into(),
                name: "Mary Leakey".into(),
                class: Class::Scientist,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "melitta_bentz".into(),
                name: "Melitta Bentz".into(),
                class: Class::Merchant,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "rabindranath_tagore".into(),
                name: "Rabindranath Tagore".into(),
                class: Class::Writer,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    ("The Home and the World".into(), WorkKind::Writing),
                    ("The Gardener".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "sergei_korolev".into(),
                name: "Sergei Korolev".into(),
                class: Class::Engineer,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "sergey_gorshkov".into(),
                name: "Sergei Gorshkov".into(),
                class: Class::Admiral,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "sudirman".into(),
                name: "Sudirman".into(),
                class: Class::General,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "vincent_van_gogh".into(),
                name: "Vincent van Gogh".into(),
                class: Class::Artist,
                era: Era::Atomic,
                cost: 96000,
                ability: Ability::Works(vec![
                    ("Starry Night".into(), WorkKind::Art(ArtKind::Landscape)),
                    (
                        "Café Terrace at Night".into(),
                        WorkKind::Art(ArtKind::Landscape),
                    ),
                    ("The Night Café".into(), WorkKind::Art(ArtKind::Landscape)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "abdus_salam".into(),
                name: "Abdus Salam".into(),
                class: Class::Scientist,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "ahmad_shah_massoud".into(),
                name: "Ahmad Shah Massoud".into(),
                class: Class::General,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "amrita_sher_gil".into(),
                name: "Amrita Sher-Gil".into(),
                class: Class::Artist,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Works(vec![
                    ("Three Girls".into(), WorkKind::Art(ArtKind::Portrait)),
                    ("Bride's Toilet".into(), WorkKind::Art(ArtKind::Portrait)),
                    ("Self Portrait".into(), WorkKind::Art(ArtKind::Portrait)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "boris_orlovsky".into(),
                name: "Boris Orlovsky".into(),
                class: Class::Artist,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Works(vec![
                    ("Mikhail Kutuzov".into(), WorkKind::Art(ArtKind::Sculpture)),
                    ("Alexander Column".into(), WorkKind::Art(ArtKind::Sculpture)),
                    (
                        "Bust of Tsar Alexander".into(),
                        WorkKind::Art(ArtKind::Sculpture),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "carl_sagan".into(),
                name: "Carl Sagan".into(),
                class: Class::Scientist,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "charles_correa".into(),
                name: "Charles Correa".into(),
                class: Class::Engineer,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "clancy_fernando".into(),
                name: "Clancy Fernando".into(),
                class: Class::Admiral,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "estee_lauder".into(),
                name: "Estée Lauder".into(),
                class: Class::Merchant,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "gabriela_mistral".into(),
                name: "Gabriela Mistral".into(),
                class: Class::Writer,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Works(vec![
                    (
                        "Lecturas para mujeres (Books for Women)".into(),
                        WorkKind::Writing,
                    ),
                    (
                        "Sonetos de la Muerte (Sonnets of Death)".into(),
                        WorkKind::Writing,
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "gauhar_jaan".into(),
                name: "Gauhar Jaan".into(),
                class: Class::Musician,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Works(vec![
                    ("Raga Khamaj Jogiya".into(), WorkKind::Music),
                    ("Raga Bhairavi".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "gustav_klimt".into(),
                name: "Gustav Klimt".into(),
                class: Class::Artist,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Works(vec![
                    ("The Kiss".into(), WorkKind::Art(ArtKind::Unclassified)),
                    (
                        "Avenue in the Park of Schloss Kammer".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                    (
                        "Farm Garden with Sunflowers".into(),
                        WorkKind::Art(ArtKind::Unclassified),
                    ),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "jamsetji_tata".into(),
                name: "Jamsetji Tata".into(),
                class: Class::Merchant,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "joseph_paxton".into(),
                name: "Joseph Paxton".into(),
                class: Class::Engineer,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "karel_capek".into(),
                name: "Karel Capek".into(),
                class: Class::Writer,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Works(vec![
                    (
                        "Rossum’s Universal Robots (R.U.R.)".into(),
                        WorkKind::Writing,
                    ),
                    ("War with the Newts".into(), WorkKind::Writing),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "kenzo_tange".into(),
                name: "Kenzo Tange".into(),
                class: Class::Engineer,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "mary_cassatt".into(),
                name: "Mary Cassatt".into(),
                class: Class::Artist,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Works(vec![
                    (
                        "Lydia Leaning on Her Arms".into(),
                        WorkKind::Art(ArtKind::Portrait),
                    ),
                    ("The Child's Bath".into(), WorkKind::Art(ArtKind::Portrait)),
                    ("The Cup of Tea".into(), WorkKind::Art(ArtKind::Portrait)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "masaru_ibuka".into(),
                name: "Masaru Ibuka".into(),
                class: Class::Merchant,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "mykola_leontovych".into(),
                name: "Mykola Leontovych".into(),
                class: Class::Musician,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Works(vec![
                    ("Carol of the Bells".into(), WorkKind::Music),
                    ("Prelude for Choir".into(), WorkKind::Music),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "stephanie_kwolek".into(),
                name: "Stephanie Kwolek".into(),
                class: Class::Scientist,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "vijaya_wimalaratne".into(),
                name: "Vijaya Wimalaratne".into(),
                class: Class::General,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
            PersonDef {
                id: "wassily_kandinsky".into(),
                name: "Wassily Kandinsky".into(),
                class: Class::Artist,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Works(vec![
                    ("Composition 8".into(), WorkKind::Art(ArtKind::Unclassified)),
                    ("Blue Rider".into(), WorkKind::Art(ArtKind::Unclassified)),
                    ("Red Square".into(), WorkKind::Art(ArtKind::Unclassified)),
                ]),
                limitations: vec![
                    "Great Works creation supported; work-specific yield exceptions omitted."
                        .into(),
                ],
            },
            PersonDef {
                id: "wernher_von_braun".into(),
                name: "Wernher von Braun".into(),
                class: Class::Engineer,
                era: Era::Information,
                cost: 132000,
                ability: Ability::Unsupported(
                    "Individual historical ability not implemented".into(),
                ),
                limitations: vec!["Historical active/passive abilities unsupported.".into()],
            },
        ]
    })
}
