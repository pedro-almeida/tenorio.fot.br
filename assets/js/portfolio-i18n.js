/*
[PT-BR]: Traduções locais das legendas e descrições das fotografias autorizadas da galeria pública.
[EN-GB]: Local translations for captions and descriptions of authorised public-gallery photographs.
[AI-CTX]:
@llm-context: Public portfolio copy at assets/js/portfolio-i18n.js, loaded before assets/js/main.js.
@llm-invariant: Contains no client identity beyond already-public photo descriptions; every locale has each photo's title and informative alt text.
@llm-ui: Supplies translated unique photo labels, captions, descriptions and lightbox position text in five supported languages.
*/
(function (root) {
  'use strict';
  root.TENORIO_PORTFOLIO_I18N = {
    'pt-BR': {
      expand: 'Ampliar foto {code}: {title}',
      position: 'Foto {current} de {total}',
      photos: {
        a01: { title: 'Ensaio externo · Cariri Cearense', alt: 'Mulher sorrindo de vestido branco rendado e tiara clara, sentada em poltrona sob luz suave' },
        a03: { title: 'Ensaio em café · Cariri Cearense', alt: 'Mulher de blusa vermelha de um ombro só, sentada em sofá de cafeteria e segurando um copo de café' },
        a04: { title: 'Ensaio em café · Cariri Cearense', alt: 'Mulher de conjunto jeans sentada em poltrona preta de cafeteria, com bolsa de corrente sob luz quente' },
        a05: { title: 'Retrato · Cariri Cearense', alt: 'Mulher de cabelos cacheados e vestido preto refletida em espelho de moldura dourada' },
        a06: { title: 'Ensaio noturno · Cariri Cearense', alt: 'Mulher segurando uma pequena torta com vela faísca acesa em primeiro plano' },
        a07: { title: 'Retrato profissional · Cariri Cearense', alt: 'Mulher de blusa preta sorrindo para a câmera diante de fundo neutro' },
        a08: { title: 'Ensaio externo · Cariri Cearense', alt: 'Mulher de cabelos cacheados e vestido bege de perfil sob luz natural, diante de árvore com flores laranjas' },
        a09: { title: 'Retrato · Cariri Cearense', alt: 'Mulher sorrindo com blusa roxa de um ombro só em alameda arborizada' },
        a10: { title: 'Retrato corporativo · Cariri Cearense', alt: 'Pessoa de camisa amarela e calça branca passando diante de fachada azul com porta e janela brancas' },
        a11: { title: 'Gestante e família · Cariri Cearense', alt: 'Casal sorrindo em ensaio gestante ao ar livre, na grama sob luz dourada de fim de tarde' },
        a12: { title: 'Ensaio externo · Horto, Juazeiro do Norte', alt: 'Mulher sorrindo de vestido verde entre árvores no Horto, sob luz dourada de fim de tarde' },
        'formatura-arthur': { title: 'Formatura · Cariri Cearense', alt: 'Arthur sorrindo de capelo e beca pretos, jabô branco e laço azul, segurando o canudo da Universidade Federal do Cariri' }
      }
    },
    'en-GB': {
      expand: 'Enlarge photo {code}: {title}',
      position: 'Photo {current} of {total}',
      photos: {
        a01: { title: 'Outdoor session · Cariri, Ceará', alt: 'Woman smiling in a white lace dress and pale headband, seated in an armchair in soft light' },
        a03: { title: 'Café session · Cariri, Ceará', alt: 'Woman in a red one-shoulder top, seated on a café sofa and holding a cup of coffee' },
        a04: { title: 'Café session · Cariri, Ceará', alt: 'Woman in a denim outfit seated in a black café armchair, with a chain-strap bag in warm light' },
        a05: { title: 'Portrait · Cariri, Ceará', alt: 'Woman with curly hair and a black dress reflected in a gold-framed mirror' },
        a06: { title: 'Evening session · Cariri, Ceará', alt: 'Woman holding a small tart with a lit sparkler candle in the foreground' },
        a07: { title: 'Professional portrait · Cariri, Ceará', alt: 'Woman in a black top smiling at the camera against a neutral background' },
        a08: { title: 'Outdoor session · Cariri, Ceará', alt: 'Woman with curly hair in a beige dress, in profile in natural light beside a tree with orange flowers' },
        a09: { title: 'Portrait · Cariri, Ceará', alt: 'Woman smiling in a purple one-shoulder top on a tree-lined path' },
        a10: { title: 'Business portrait · Cariri, Ceará', alt: 'Person in a yellow shirt and white trousers walking past a blue façade with a white door and window' },
        a11: { title: 'Maternity and family · Cariri, Ceará', alt: 'Couple smiling during an outdoor maternity session on grass in golden late-afternoon light' },
        a12: { title: 'Outdoor session · Horto, Juazeiro do Norte', alt: 'Woman smiling in a green dress among trees at Horto in golden late-afternoon light' },
        'formatura-arthur': { title: 'Graduation · Cariri, Ceará', alt: 'Arthur smiling in a black cap and gown with a white jabot and blue bow, holding a Federal University of Cariri diploma tube' }
      }
    },
    uk: {
      expand: 'Збільшити фото {code}: {title}',
      position: 'Фото {current} з {total}',
      photos: {
        a01: { title: 'Виїзна фотосесія · Карірі, Сеара', alt: 'Жінка усміхається у білій мереживній сукні та світлому обручі, сидячи у кріслі в м’якому світлі' },
        a03: { title: 'Фотосесія в кафе · Карірі, Сеара', alt: 'Жінка в червоній блузі на одне плече сидить на дивані в кафе й тримає чашку кави' },
        a04: { title: 'Фотосесія в кафе · Карірі, Сеара', alt: 'Жінка в джинсовому одязі сидить у чорному кріслі кафе з сумкою на ланцюжку в теплому світлі' },
        a05: { title: 'Портрет · Карірі, Сеара', alt: 'Жінка з кучерявим волоссям у чорній сукні відображається в дзеркалі в золотій рамі' },
        a06: { title: 'Вечірня фотосесія · Карірі, Сеара', alt: 'Жінка тримає невеликий тарт із запаленою свічкою-феєрверком на передньому плані' },
        a07: { title: 'Діловий портрет · Карірі, Сеара', alt: 'Жінка в чорній блузі усміхається в камеру на нейтральному тлі' },
        a08: { title: 'Виїзна фотосесія · Карірі, Сеара', alt: 'Жінка з кучерявим волоссям у бежевій сукні стоїть у профіль біля дерева з помаранчевими квітами в природному світлі' },
        a09: { title: 'Портрет · Карірі, Сеара', alt: 'Жінка усміхається у фіолетовій блузі на одне плече на алеї з деревами' },
        a10: { title: 'Діловий портрет · Карірі, Сеара', alt: 'Людина в жовтій сорочці та білих штанах проходить повз синій фасад із білими дверима й вікном' },
        a11: { title: 'Вагітність і родина · Карірі, Сеара', alt: 'Пара усміхається під час виїзної фотосесії вагітності на траві в золотому світлі надвечір’я' },
        a12: { title: 'Виїзна фотосесія · Орту, Жуазейру-ду-Норті', alt: 'Жінка усміхається у зеленій сукні серед дерев в Орту в золотому світлі надвечір’я' },
        'formatura-arthur': { title: 'Випускний · Карірі, Сеара', alt: 'Артур усміхається в чорній академічній шапочці й мантії з білим жабо та синім бантом, тримаючи диплом Університету Федерального Карірі' }
      }
    },
    it: {
      expand: 'Ingrandisci foto {code}: {title}',
      position: 'Foto {current} di {total}',
      photos: {
        a01: { title: 'Servizio all’aperto · Cariri, Ceará', alt: 'Donna sorridente con abito di pizzo bianco e cerchietto chiaro, seduta in poltrona con luce soffusa' },
        a03: { title: 'Servizio al caffè · Cariri, Ceará', alt: 'Donna con top rosso monospalla, seduta sul divano di un caffè mentre tiene una tazza' },
        a04: { title: 'Servizio al caffè · Cariri, Ceará', alt: 'Donna in abbigliamento di jeans seduta su una poltrona nera in un caffè, con borsa a catena nella luce calda' },
        a05: { title: 'Ritratto · Cariri, Ceará', alt: 'Donna con capelli ricci e abito nero riflessa in uno specchio con cornice dorata' },
        a06: { title: 'Servizio serale · Cariri, Ceará', alt: 'Donna che tiene una piccola torta con una candelina scintillante accesa in primo piano' },
        a07: { title: 'Ritratto professionale · Cariri, Ceará', alt: 'Donna con top nero che sorride alla fotocamera davanti a uno sfondo neutro' },
        a08: { title: 'Servizio all’aperto · Cariri, Ceará', alt: 'Donna con capelli ricci e abito beige di profilo nella luce naturale, accanto a un albero con fiori arancioni' },
        a09: { title: 'Ritratto · Cariri, Ceará', alt: 'Donna sorridente con top viola monospalla su un viale alberato' },
        a10: { title: 'Ritratto aziendale · Cariri, Ceará', alt: 'Persona con camicia gialla e pantaloni bianchi passa davanti a una facciata blu con porta e finestra bianche' },
        a11: { title: 'Maternità e famiglia · Cariri, Ceará', alt: 'Coppia sorridente durante un servizio di maternità all’aperto sull’erba nella luce dorata del tardo pomeriggio' },
        a12: { title: 'Servizio all’aperto · Horto, Juazeiro do Norte', alt: 'Donna sorridente con abito verde tra gli alberi di Horto nella luce dorata del tardo pomeriggio' },
        'formatura-arthur': { title: 'Laurea · Cariri, Ceará', alt: 'Arthur sorride con tocco e toga neri, jabot bianco e fiocco blu, tenendo il tubo del diploma dell’Università Federale del Cariri' }
      }
    },
    es: {
      expand: 'Ampliar foto {code}: {title}',
      position: 'Foto {current} de {total}',
      photos: {
        a01: { title: 'Sesión al aire libre · Cariri, Ceará', alt: 'Mujer sonriente con vestido blanco de encaje y diadema clara, sentada en un sillón bajo una luz suave' },
        a03: { title: 'Sesión en una cafetería · Cariri, Ceará', alt: 'Mujer con blusa roja de un hombro, sentada en el sofá de una cafetería y sosteniendo una taza de café' },
        a04: { title: 'Sesión en una cafetería · Cariri, Ceará', alt: 'Mujer con conjunto vaquero sentada en un sillón negro de cafetería, con bolso de cadena bajo una luz cálida' },
        a05: { title: 'Retrato · Cariri, Ceará', alt: 'Mujer de cabello rizado y vestido negro reflejada en un espejo con marco dorado' },
        a06: { title: 'Sesión nocturna · Cariri, Ceará', alt: 'Mujer sosteniendo una pequeña tarta con una vela chispeante encendida en primer plano' },
        a07: { title: 'Retrato profesional · Cariri, Ceará', alt: 'Mujer con blusa negra sonriendo a la cámara frente a un fondo neutro' },
        a08: { title: 'Sesión al aire libre · Cariri, Ceará', alt: 'Mujer de cabello rizado y vestido beige de perfil bajo luz natural, junto a un árbol con flores naranjas' },
        a09: { title: 'Retrato · Cariri, Ceará', alt: 'Mujer sonriente con blusa morada de un hombro en un paseo arbolado' },
        a10: { title: 'Retrato corporativo · Cariri, Ceará', alt: 'Persona con camisa amarilla y pantalones blancos pasa ante una fachada azul con puerta y ventana blancas' },
        a11: { title: 'Maternidad y familia · Cariri, Ceará', alt: 'Pareja sonriente durante una sesión de maternidad al aire libre, sobre césped con luz dorada de última hora de la tarde' },
        a12: { title: 'Sesión al aire libre · Horto, Juazeiro do Norte', alt: 'Mujer sonriente con vestido verde entre los árboles de Horto bajo la luz dorada de última hora de la tarde' },
        'formatura-arthur': { title: 'Graduación · Cariri, Ceará', alt: 'Arthur sonríe con birrete y toga negros, jabot blanco y lazo azul, y sostiene el tubo del diploma de la Universidad Federal de Cariri' }
      }
    }
  };
}(typeof window !== 'undefined' ? window : globalThis));
