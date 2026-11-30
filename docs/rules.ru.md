# SKLint: документация предупреждений

Все правила работают для `.py` и `.pyi`. Для правил докстрингов `SK6xx` подавление строки ищется на последней строке соответствующего докстринга, как в pydoclint:

```python
def f():
    """
    Описание
    """  # noqa: SK601
```

## Автоисправления и форматтер

CLI-команда `sklint format` и VSCode formatter используют один и тот же механизм безопасных исправлений из ядра. Автофикс применяется только там, где изменение можно выполнить без самостоятельного придумывания смысла кода: удаление whitespace, нормализация пустых строк, перенос/переоформление кавычек, добавление технических пустых строк, перестановка структурированных секций, перестроение `Attributes` по фактическим dataclass-полям, исправление типов атрибутов по аннотациям и генерация `TODO`-заготовок там, где без текста человека не обойтись.

В VSCode форматтер по умолчанию выключен и включается настройкой `sklint.formatting.enabled = true`. Команда `SKLint: Fix All Safe Diagnostics` использует тот же встроенный форматтер.

Расширенная справка по правилу показывается в hover при наведении на код `SKxxx` внутри подавления `# noqa: SKxxx` или `# sklint: ignore SKxxx`.

## SK001 — TrailingWhitespace

**Уровень:** информационный.  
**Autofix:** есть.

Сообщает о пробелах и табах в конце строки. В VSCode отображается как информационная диагностика.

## SK101 — TodoComment

**Уровень:** strict-only.  
**Autofix:** нет.

В строгом режиме запрещает `TODO` в комментариях.

## SK201 — PrintStatement

**Уровень:** обычный.  
**Autofix:** нет.

Запрещает вызовы `print(...)` вне блока `if __name__ == "__main__":`.
Правило является проектным аналогом Ruff `T201`: вывод CLI допускается только в явной точке входа, а production/runtime-код должен использовать другой механизм вывода или логирования. Подавление SKLint выполняется только внутренним селектором `# noqa: SK201`. Ruff-селектор `T201` остаётся собственностью Ruff и SKLint его не интерпретирует.

## SK211 — CommentCyrillicSentenceCapitalized

**Уровень:** обычный.  
**Autofix:** есть.

Кириллические предложения в комментариях должны начинаться с заглавной буквы. Точка после цифры и точка внутри известных сокращений не считается концом предложения, поэтому конструкции вроде `Python 3.14 работает` и `и т.д. работает` не требуют заглавной буквы после такой точки. Директивы `noqa`, `type: ignore`, `pyright`, `ruff`, `pylint`, `sklint` и похожие служебные комментарии игнорируются.

## SK212 — CommentTrailingPeriod

**Уровень:** обычный.  
**Autofix:** есть.

Комментарий не должен заканчиваться точкой. Точки внутри комментария между предложениями разрешены, но финальная точка убирается. Точка после цифры и точка внутри известных сокращений не считается завершающей точкой предложения, поэтому комментарий может заканчиваться конструкциями вроде `Python 3.14`, `т.д.`, `т.п.`.


## SK301 — NestedClassBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

Во вложенных классах между методами должна быть ровно одна пустая строка. В остальных местах тела вложенного класса пустые строки запрещены.

## SK302 — NestedFunctionBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

Во вложенных функциях не должно быть пустых строк в теле вообще.

## SK303 — RegularClassMethodBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

В обычных, не вложенных и не stub-классах между методами должно быть ровно две пустые строки.

## SK305 — FunctionBodyConsecutiveBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

Внутри функций и методов не должно быть больше одной пустой строки подряд.

## SK306 — StandaloneTopLevelObjectBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

Самостоятельные функции и классы верхнего уровня должны отделяться друг от друга ровно тремя пустыми строками, даже если имя начинается с `_`. Приватные helper-объекты, используемые только следующим объектом, обрабатываются правилом `SK310`; приватные entry/demo-функции, вызываемые из следующего блока `if __name__ == "__main__":`, считаются самостоятельными объектами.

## SK307 — MainBlockBlankLinesBefore

**Уровень:** обычный.  
**Autofix:** есть.

Между блоком `if __name__ == "__main__":` и тем, что идёт до него, должно быть ровно три пустые строки.

## SK308 — MainBlockConsecutiveBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

Внутри блока `if __name__ == "__main__":` не должно быть больше одной пустой строки подряд.

## SK309 — FinalNewline

**Уровень:** обычный.  
**Autofix:** есть.

Файл не должен заканчиваться переносом строки. Форматтер удаляет финальный `
` и лишние финальные пустые строки.

## SK310 — PrivateHelperBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

Если приватная функция или приватный класс верхнего уровня используется только в следующей функции или классе ниже, между helper-объектом и использующим его объектом должно быть ровно две пустые строки.

## SK311 — StubClassMethodBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

Для классов-заглушек, у которых методы не содержат реализации (`...`, `pass`, `raise NotImplementedError`) или класс вообще не содержит методов и атрибутов, между методами должна быть ровно одна пустая строка.

## SK312 — StubClassBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

Между top-level классами-заглушками должно быть ровно две пустые строки.

## SK313 — StubEllipsisDocstringBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

В функциях и методах-заглушках между строкой `...` и следующим за ней строковым описанием не должно быть пустой строки.

## SK314 — TypeCheckingStubClassBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

Внутри блока `if TYPE_CHECKING:` между классами-заглушками без аргументов наследования и без методов должна быть ровно одна пустая строка.

## SK315 — StubDocstringEllipsisBlankLines

**Уровень:** обычный.  
**Autofix:** есть.

В функциях и методах-заглушках между закрывающей строкой докстринга и следующей за ним строкой `...` не должно быть пустой строки. `SK613` такие заглушки не проверяет.

## SK601 — DocstringLineTooLong

**Уровень:** обычный.  
**Autofix:** частичный: длинные строки описания переносятся по ближайшему пробелу; строки элементов `Args`/`Attributes`/`Raises` исправляет `SK624`.

Строка докстринга не должна превышать 72 символа от начала строки, включая тройные кавычки, но исключая пробелы в конце строки и перенос строки. В VSCode подчёркивается только хвост строки после 72-го символа.

## SK602 — DocstringConfiguredStyle

**Уровень:** обычный.  
**Autofix:** структурный formatter приводит создаваемые/добавляемые секции к настроенному стилю; произвольный существующий докстринг целиком автоматически не переписывается.

Стиль докстринга должен совпадать с effective style SKLint. По умолчанию formatter и продукт используют Google style; через `formatter-docstring-style` / `sklint.formatting.docstringStyle` либо pydoclint `style` можно выбрать `google`, `numpy` или `sphinx`. `SK602`, pydoclint-порт и formatter используют один и тот же effective style, поэтому они не должны требовать взаимоисключающие форматы.

## SK603 — DocstringSectionTrailingPeriod

**Уровень:** обычный.  
**Autofix:** есть.

Последняя непустая строка каждой секции докстринга не должна заканчиваться точкой. Точки внутри секции между предложениями разрешены. Точка после цифры и точка внутри известных сокращений вроде `т.д.` / `т.п.` не считается завершающей точкой предложения.

## SK604 — DocstringRequiresCyrillic

**Уровень:** обычный.  
**Autofix:** нет.

Докстринг не должен быть полностью английским. Если в докстринге есть буквы, но нет кириллицы, SKLint считает его неподходящим.

## SK605 — DocstringProcessStyle

**Уровень:** обычный.  
**Autofix:** нет.

Описание функции, метода или класса должно формулироваться как процесс/состояние, а не как действие-глагол: `Ожидание обновления`, а не `Ожидать обновления`.

## SK606 — DocstringUnknownSection

**Уровень:** обычный.  
**Autofix:** нет.

Разрешены только секции `Args`, `Attributes`, `Returns`, `Yields`, `Raises`. Секция `Yields` используется для генераторов. Другие секции запрещены.

## SK607 — NestedDocstringBlankLine

**Уровень:** обычный.  
**Autofix:** есть.

Докстринги вложенных функций, методов и классов не должны содержать пустые строки.

## SK608 — NestedDocstringCanBeOneLine

**Уровень:** обычный.  
**Autofix:** есть.

Если докстринг вложенного объекта уже фактически однострочный и помещается в 72 символа вместе с кавычками, он должен быть записан в одну строку.

## SK609 — FinalConstantMissingDocstring

**Уровень:** обычный.  
**Autofix:** есть только как явное действие, создающее заготовку; массовый форматтер его не применяет.

Константа с аннотацией `Final` должна иметь строку-докстринг с описанием сразу после объявления. Если значение константы записано многострочно, докстринг должен идти сразу после завершения всего присваивания.

## SK610 — FinalConstantDocstringCanBeOneLine

**Уровень:** обычный.  
**Autofix:** есть.

Короткий докстринг константы должен быть записан в одну строку.

## SK611 — ModuleDocstringCanBeOneLine

**Уровень:** обычный.  
**Autofix:** есть.

Короткий докстринг модуля в начале файла должен быть записан в одну строку.

## SK612 — PublicDocstringQuotesOwnLines

**Уровень:** обычный.  
**Autofix:** частичный.

У невложенных функций, методов и классов открывающие и закрывающие тройные кавычки должны находиться на отдельных строках.

## SK613 — BlankLineAfterDocstring

**Уровень:** обычный.  
**Autofix:** есть.

После многострочного докстринга функции, метода или класса должна идти пустая строка. Однострочные докстринги вида `"""Описание"""` и функции/методы-заглушки с `...` это правило не проверяет.

## SK614 — DocstringMissingDescription

**Уровень:** обычный.  
**Autofix:** есть только как явное действие, создающее заготовку; массовый форматтер его не применяет.

У функции, метода или класса всегда должно быть описание помимо `Args`, `Attributes`, `Returns`, `Yields`, `Raises`.

## SK615 — DocstringDescriptionSectionGap

**Уровень:** обычный.  
**Autofix:** есть.

Если после описания идут секции, между описанием и первой секцией нужна пустая строка внутри докстринга.

## SK616 — DocstringRedundantObjectPrefix

**Уровень:** обычный.  
**Autofix:** есть.

Описание не должно начинаться со слов `Метод`, `Функция`, `Класс`.

## SK617 — DocstringCyrillicSentenceCapitalized

**Уровень:** обычный.  
**Autofix:** есть для первой буквы.

Кириллические предложения должны начинаться с большой буквы. Точка после цифры и точка внутри известных сокращений вроде `т.д.` / `т.п.` не начинает новое предложение.

## SK618 — DocstringTrailingWhitespace

**Уровень:** обычный.  
**Autofix:** есть.

В конце строк докстринга запрещены пробелы и табы, кроме ровно двух пробелов перед переносом строки для намеренного markdown-переноса.

## SK619 — DataclassAttributesMissingInherited

**Уровень:** обычный.  
**Autofix:** безопасно перестраивает существующую полную секцию `Attributes`; добавление отсутствующих смысловых описаний доступно только как явное действие и не применяется массовым форматтером.

Для `dataclass`/`dataclass_transform`-структур секция `Attributes` должна перечислять все поля, включая унаследованные поля базовых классов из текущего файла, и идти в том же порядке, в котором эти поля формируются после наследования.

## SK620 — DataclassAttributeTypeMismatch

**Уровень:** обычный.  
**Autofix:** есть: переписывает типы в `Attributes` по фактическим аннотациям dataclass-полей.

Типы атрибутов в секции `Attributes` должны совпадать с аннотациями полей dataclass, включая унаследованные поля. При сравнении игнорируются inline-комментарии в аннотациях полей и различия между одинарными и двойными кавычками в строковых `Literal`.

## SK621 — ModuleDocstringNoGapBeforeCode

**Уровень:** обычный.  
**Autofix:** есть.

После докстринга модуля не должно быть пустых строк перед следующим кодом.

## SK622 — FunctionSectionsNoBlankLinesBetween

**Уровень:** обычный.  
**Autofix:** есть.

В докстрингах функций и методов между `Args`, `Returns`, `Yields`, `Raises` не должно быть пустых строк.

## SK623 — FunctionSectionOrder

**Уровень:** обычный.  
**Autofix:** есть.

Секции функций и методов должны идти строго в порядке `Args`, `Returns`, `Yields`, `Raises`. Автофикс переставляет уже существующие секции в правильный порядок, не генерируя смысловое описание.

## SK624 — DocstringItemContinuationStartsNextLine

**Уровень:** обычный.  
**Autofix:** есть.

Если описание аргумента, атрибута или исключения не помещается на одну строку, оно должно начинаться со следующей строки после дополнительного отступа.

## SK625 — PrivateMethodDocstringMissing

**Уровень:** strict-only.
**Autofix:** нет.

В strict-режиме приватный метод класса (`_method`, `__helper`) должен иметь собственный докстринг. Это правило не применяется к локальным вложенным функциям, к setter/deleter свойства и к методам с `@overload`, `@typing.override` или явно отключённым декоратором. Геттеры `@property` проверяет отдельное SK627.

## SK626 — PrivateClassDocstringMissing

**Уровень:** strict-only.
**Autofix:** нет.

Приватные классы (в том числе вложенные) должны иметь докстринг класса. Настроенный явно игнорируемый декоратор может исключить соответствующий класс.

## SK627 — PrivatePropertyDocstringMissing

**Уровень:** strict-only.
**Autofix:** нет.

Приватный геттер `@property` или `@functools.cached_property` должен иметь докстринг. Методы `@getter.setter` и `@getter.deleter` повторно не проверяются; декораторы `@overload`, `@typing.override` и явно отключённые исключены.

## SK628 — PrivateConstantDocstringMissing

**Уровень:** strict-only.
**Autofix:** нет.

Приватной константе с именем вида `_MAX_RETRIES` на уровне модуля или класса требуется непосредственно следующий строковый литерал-описание, как у `SK609`. Локальные переменные функций, `__all__` и неподтверждённые верхним регистром имена не затрагиваются. **`Final`, распознаваемый SK609 (`: Final` / `:Final`), исключён из SK628**, без двойной диагностики. Для aliased/qualified `Final`, ещё не распознаваемого SK609, strict-only SK628 сохраняет проверку, чтобы отсутствие описания не осталось незамеченным.

Все новые правила SK625–SK628 работают **только в strict-режиме** (явный `select` при strict=false не активирует их). Они не применяются к `.pyi` и `.ipynb`, но существующие проверки этих файлов остаются без изменений. Подавления `# noqa: SK625` и `[tool.sklint].ignore` работают по обычному механизму SKLint.

Настраиваемое исключение для декораторов в `pyproject.toml`:

```toml
[tool.sklint]
strict = true
docstring_ignore_decorators = ["myapp.decorators.generated"]
```

Также читается стандартное `[tool.ruff.lint.pydocstyle].ignore-decorators` из **этого же `pyproject.toml`**, если не указан свой `docstring_ignore_decorators`. Обрабатываются импортные алиасы и декораторы-вызовы. Поддержка отдельного `ruff.toml` не заявляется.

## SK701 — DynamicSelfAttributeOutsideInit

**Уровень:** обычный.  
**Autofix:** нет.

Предупреждает о динамическом атрибуте `self`, который вводится присваиванием через `self.<name> = ...` вне `__init__` / `__post_init__` / `__setstate__` и не объявлен в теле класса или аннотациях класса. Обычные чтения такого атрибута не дублируются отдельными предупреждениями.

Граница правила намеренно узкая: оно не дублирует случай `obj.unknown = ...`, который Pyright/Pylance уже умеет диагностировать как `reportAttributeAccessIssue`. `SK701` закрывает другой случай: атрибут создаётся внутри обычного метода через `self.generated = ...`, после чего используется как будто он является нормальным полем экземпляра. Pyright в строгом режиме оставляет такой файл без diagnostics, поэтому именно этот паттерн считается кандидатом на “белый” динамический элемент.

В VSCode расширение дополнительно фильтрует `SK701`: если рядом уже есть diagnostics Pyright/Pylance или атрибут покрыт semantic token, предупреждение SKLint скрывается.

Пример:

```python
class Box:
    def attach(self) -> None:
        self.generated = 1

    def read(self) -> int:
        return self.generated
```

Как исправить:

```python
class Box:
    generated: int

    def attach(self) -> None:
        self.generated = 1

    def read(self) -> int:
        return self.generated
```


## SK702 — DynamicObjectAttributeAssignment

**Уровень:** обычный.  
**Autofix:** нет.

Атрибуты объектов, созданных из известных динамических контейнеров, должны быть объявлены в классе заранее. Правило покрывает случай, когда Pyright/Pylance молчит из-за динамического `__getattr__` / `__setattr__`, а имя атрибута в VSCode остаётся “белым”.

Граница правила: `SK702` проверяет только локально видимые классы, экземпляры которых созданы прямым вызовом конструктора (`obj = ClassName()`), и только классы с собственными динамическими attribute hooks или с базами `DataDict` / `BaseConcConfig`. Обычные классы без таких hooks не проверяются, потому что их неизвестные атрибуты Pyright уже диагностирует сам.

Пример нарушения:

```python
class Common(BaseConcConfig):
    pass

common = Common()
common.camera_config = CameraConfig()
```

Как исправить:

```python
class Common(BaseConcConfig):
    camera_config: CameraConfig | None = None
```

В VSCode расширение дополнительно фильтрует `SK702`: если рядом уже есть diagnostics Pyright/Pylance или атрибут покрыт semantic token, предупреждение SKLint скрывается.

## SK900 — UnusedSuppression

**Уровень:** обычный.  
**Autofix:** безопасный selector-level fix.

Сообщает о подавлениях SKLint, которые больше не подавляют актуальные предупреждения. Использование считается отдельно для каждого selector-а; при перекрытии broad/exact suppressions ответственность получает наиболее локальное и специфичное подавление. Formatter удаляет только лишний SKLint selector/segment и сохраняет соседние Ruff/Flake8-коды и обычные комментарии. Поддерживаются `noqa`, `sklint: ignore/disable`, catch-all suppressions, `enable`, prefix selectors и алиасы `DOCxxx ↔ SKDxxx`. Bare `# noqa` без явного SKLint selector-а не считается подавлением SKLint.

Для `SK901` explicit local selector на первой или закрывающей строке многострочного simple statement может владеть всеми `SK901` diagnostics внутри этого statement. Selector становится used только после реального подавления; иначе SK900 сохраняется. Средние continuation-строки остаются line-local, а compound statements не превращают такой comment в function/block-wide suppression.

## SK401 — AssignmentOperatorSpacing

**Уровень:** обычный.  

Оператор присваивания `=` должен иметь пробелы с обеих сторон. Исключения: `==`, `!=`, `<=`, `>=`, `:=` и случай, когда `=` стоит последним значимым символом строки перед переносом.

Autofix: безопасно нормализует пробелы вокруг `=`.

Пробелы вокруг арифметических, битовых, сравнительных и boolean-операторов не дублируются: их следует закрывать Ruff/pycodestyle правилами `E225`, `E226`, `E227` и `E228`.

Современный typing-синтаксис тоже не дублируется: используйте Ruff `UP006`, `UP007`, `UP045` и `UP040`.

## SK403 — MultilineBracketItemLayout

**Уровень:** обычный.  

Если скобочная конструкция раскрыта на несколько строк, элементы внутри должны идти с отступом и по одному на строку. Однострочные вызовы вида `Point(x, y)` не затрагиваются; правило срабатывает только для раскрытых конструкций вида `Point(
    x, y
)`. Подчёркивается первый лишний элемент на строке, например `y`.

Autofix: доступна только unsafe/manual suggestion для простых случаев; bulk formatter её не применяет автоматически.

## SK404 — TrailingComma

**Уровень:** обычный.  

Висящая запятая — это запятая, после которой нет следующего элемента и сразу закрывается `)`, `]` или `}`. Обычные многострочные сигнатуры, import-блоки и одноэлементные tuple-литералы вида `(value,)` не нарушают это правило.

Autofix: удаляет висящую запятую.

## SK502 — FromImportOnly

**Уровень:** обычный.  

Импорты должны быть выполнены через форму `from module import name`. `import sys` допускается, если в файле используется `sys.platform` или `sys.version_info` для runtime-ветвления.

Один безусловный `import ast` без псевдонима на уровне модуля допускается для явного реэкспорта объекта модуля. Имя `ast` должно входить в литеральный список или кортеж `__all__` в том же модуле. При повторной привязке или затенении имени, либо при неоднозначном формировании `__all__`, правило сохраняет предупреждение.

Autofix: отсутствует — безопасно вывести требуемый `from ... import ...` для всех вариантов импорта и областей видимости нельзя.

## SK503 — PreferSysPlatform

**Уровень:** обычный.  

`os.name` менее информативен, чем `sys.platform`. Для проверок платформы используйте `sys.platform`.

Autofix: отсутствует — замена требует согласованного изменения/import-а `sys` и проверки shadowing.

## SK504 — DirectSysPlatformImport

**Уровень:** обычный.  

`from sys import platform` запрещён для проверок платформы. Pylance/Pyright лучше понимает ветвления в форме `import sys` + `if sys.platform ...`.

Autofix: условный и fail-closed. Он переписывает `from sys import platform` в `import sys` только когда все обнаруженные обращения к импортированному имени находятся в поддерживаемых простых `if platform ...` / `elif platform ...` guards. Если binding также используется в decorator expression, default/kwdefault, annotation, comprehension, lambda, class base/keyword, match guard, module-level expression, shadowed scope или любом другом неоднозначном месте, safe fix не предлагается и formatter оставляет исходный import/binding без изменения. Смешанное состояние `import sys` + оставшийся unqualified `platform` недопустимо.

## SK505 — DefinitionOrder

**Уровень:** обычный.  

Функции и классы должны быть объявлены выше первого **eager** использования во время module/class definition phase. Обычные global-name lookup внутри тела функции/метода/async-функции являются deferred и не требуют перестановки определения, если lookup произойдёт при последующем вызове. Defaults, decorators, class bases/keywords и module/class executable expressions остаются eager. Порядок методов текущего класса проверяется отдельно в рамках SK505, а порядок `__new__` / `__init__` / `__post_init__` — правилом `SK509`.

Autofix: поддерживается встроенным форматировщиком. Форматировщик переставляет цельные блоки `def`/`class` с декораторами выше первого использования, если границы блока можно определить безопасно.

## SK509 — SpecialMethodOrder

**Уровень:** обычный.  

`__new__`, `__init__` и `__post_init__` должны идти перед обычными методами именно в таком порядке. `__new__` может отсутствовать, но если он есть, он должен идти раньше `__init__` и `__post_init__`.

Autofix: поддерживается встроенным форматировщиком. Форматировщик переставляет цельные блоки методов внутри класса в порядке `__new__`, `__init__`, `__post_init__`, затем остальные методы.

## SK506 — TryExceptFinallyForbidden

**Уровень:** обычный.  

`try`, `except` и `finally` запрещены в обычном hot runtime-коде проекта, так как такая структура часто уводит управление в исключительный путь и усложняет оптимизацию.

Явная обработка исключений разрешена в lifecycle/cleanup boundaries: `close`, `shutdown`, `cleanup`, `teardown`, `rollback`, `release`, `__exit__`, `__aexit__`, а также в приватных helper-функциях/методах, которые используются только распознанными boundaries. Project-specific boundary names можно добавить через `[tool.sklint].exception_boundary_functions`; поддерживается `*`-pattern matching. Если приватный helper также используется обычным runtime-методом, SK506 остаётся активным.

Это исключение намеренно не распространяется на `SK510`: `contextlib.suppress(...)` остаётся запрещённым в strict mode, чтобы exceptional control flow был записан явно.

Autofix: отсутствует.

## SK510 — ContextlibSuppressForbidden

**Уровень:** strict-only.  
**Autofix:** нет.

В строгом режиме запрещает `contextlib.suppress(...)`, включая `from contextlib import suppress`, алиасы импорта и форму `import contextlib as ...`. `suppress` скрывает исключительный путь управления по той же причине, по которой `SK506` предупреждает о `try`/`except`: исключение не должно бесшумно превращаться в обычное продолжение runtime-кода.

## SK511 — LazyImportsForbidden

**Уровень:** только строгий режим с версии 0.1.61.
**Autofix:** нет.

Правило отмечает модификатор `lazy` в `lazy import` и `lazy from … import …`,
а также привязки `__lazy_modules__` в области видимости модуля, в том числе
через `:=`, цель `for` и присваивание имени, объявленного `global`.
Оба механизма отложенной загрузки описаны в [PEP 810](https://peps.python.org/pep-0810/).

Проверяется синтаксис Python. Текст в строках и комментариях, обычные
импорты в `if TYPE_CHECKING` и явный выбор модуля через
`importlib.import_module(...)` допустимы для этого правила.

## SK512 — StrongReferenceCycle

**Уровень:** только строгий режим с версии 0.1.61.
**Autofix:** условный, включается вручную. По умолчанию `format` и
`check --fix` сохраняют самоссылку. Добавьте в конфигурацию проекта:

```toml
[tool.sklint]
strict = true
strong-cycle-fixes = true
```

После включения форматтер может удалить отдельную завершающую строку,
сохраняющую самоссылку в только что созданном локальном списке или словаре.
Исправление доступно в обычной функции без параметров и декораторов, когда
контейнер не возвращается и не читается в её теле. При включении настройки
учитывайте, что трассировка Python может наблюдать локальный контейнер.

Правило показывает ребро, замкнувшее доказанный цепочкой сильных ссылок цикл.
Проверяются прямолинейные участки с локально созданными контейнерами и простыми
экземплярами классов, связанными методами и простыми замыканиями.
Если потеря внешних ссылок не доказана, сообщение описывает риск удержания
до запуска циклического GC. Явное удаление ребра, его перезапись, очистка
контейнера и доказуемая очистка в `finally` учитываются при проверке.
Вызов метода простого экземпляра учитывается, если тело метода
безусловно обнуляет удерживающий атрибут. Это относится и к простому вызову
без аргументов перед `finally`, если он не получает экземпляр и не может
перепривязать локальную ссылку через замыкание. Такая же очистка распознаётся
через гарантированную регистрацию метода в `contextlib.ExitStack.callback`. Для
простого локального замыкания ребро учитывается и при перепривязке ячейки.

Живые очереди и кэши могут удерживать объекты без циклов. Их размер, работа
аллокатора и задержки освобождения в free-threaded CPython сами по себе не
приводят к этому предупреждению.

Обратную ссылку можно убрать, передавать нужный объект при вызове или явно
разрывать связь при завершении с помощью `close()`, отписки либо `finally`.

## SK513 — WeakReferencesForbidden

**Уровень:** только строгий режим с версии 0.1.62.
**Autofix:** нет.

Правило отмечает вызовы стандартных конструкторов `weakref.ref` (включая
`ReferenceType`), `proxy`, `WeakMethod`, `WeakKeyDictionary`,
`WeakValueDictionary`, `WeakSet` и `finalize`, а также соответствующих
конструкторов из `_weakref` и `_weakrefset`. Наследование от этих классов
проверяется в месте объявления. Импорт, простой прямой алиас и локальное
затенение учитываются по синтаксису. Вызов проверяется, когда имя однозначно
разрешается в стандартный API. Динамический поиск атрибутов, реэкспорт из
других модулей и передача конструктора для последующего вызова не анализируются.

Отдельное сообщение отмечает явное разрешение слабых ссылок через
`weakref_slot=True` в стандартных `dataclasses.dataclass` и
`dataclasses.make_dataclass`, а также строку `"__weakref__"` в литеральном
объявлении `__slots__` класса. Доступ к `obj.__weakref__`, проверка
существующих ссылок через `getweakrefs` или `getweakrefcount` и аннотации
сами по себе предупреждения не вызывают. Обычные классы могут поддерживать
слабые ссылки по умолчанию. Проверяется именно явное включение.

См. [документацию weakref](https://docs.python.org/3/library/weakref.html)
и [параметры dataclasses](https://docs.python.org/3/library/dataclasses.html).

## SK507 — RaiseHotPath

**Уровень:** обычный.  

`raise` разрешён только в методах `__init__`, `__post_init__`, `run`, `close`, а также в приватных helper-методах, которые используются только этими методами текущего класса. Узкое language-protocol исключение: module-level функция с точным именем `__getattr__` может явно `raise AttributeError(...)`, как требует PEP 562. Другие exception-типы в module `__getattr__` и `AttributeError` в обычных функциях по-прежнему проверяются SK507.

Autofix: отсутствует.


## SK508 — FutureAnnotationsImport

**Уровень:** обычный.  

`from __future__ import annotations` запрещён. Проект ориентируется на современный runtime и не должен менять поведение аннотаций через future-import.

Autofix: удаляет строку `from __future__ import annotations`, если она содержит только этот импорт.

## SK801 — InlineSingleUseVariable

**Уровень:** strict-only.  

Strict-only. Промежуточная переменная, которая используется ровно один раз за оставшийся lexical lifetime в текущей функции (или модуле) и может быть безопасно подставлена в непосредственно следующий логический statement, должна быть свернута. При подсчёте учитываются многострочные выражения и дополнительные последующие упоминания; при неоднозначности правило консервативно не предлагает автоматическое исправление.

Autofix: удаляет простое присваивание и подставляет выражение в полный следующий statement только после проверки, что имя больше нигде в оставшейся lexical scope не используется.

## SK802 — ReturnTernary

**Уровень:** strict-only.  

Strict-only. Последовательность `if condition: return a; return b` должна быть свернута в `return a if condition else b`.

Autofix: сворачивает простые return-ветки в тернарное выражение.

## SK803 — LoopComprehension

**Уровень:** strict-only.  

Strict-only. Простой цикл `append` в заранее созданный список должен быть заменён на list comprehension, если это делает код короче и эффективнее.

Autofix: преобразует `items = []; for x in xs: items.append(expr)` в `items = [expr for x in xs]`.

## SK804 — PublicAllTuple

**Уровень:** strict-only.  

Strict-only. Непустой модуль с публичными символами должен объявлять `__all__` именно как tuple: `__all__ = (...)`, не list.

Autofix: создаёт или переписывает простой `__all__` tuple template.

## SK805 — FileWideSuppression

**Уровень:** strict-only.  

Strict-only. В начале файла запрещены глобальные подавления предупреждений для всего файла. Правило проверяет пролог файла до первого кода, а также комментарии сразу после модульного докстринга. Локальные подавления на строках кода не запрещаются.

Запрещённые примеры:

```python
# ruff: noqa
# flake8: noqa
# pylint: disable=missing-module-docstring
# pyright: reportPrivateUsage=false
# type: ignore
# mypy: ignore-errors
# sklint: ignore=SK804
```

Autofix: безопасно удаляет только запрещённый file-wide suppression segment, сохраняя соседний обычный комментарий. Раскрывшиеся после этого реальные diagnostics проверяются на следующем formatter-round.


# Rust-native pydoclint port и дополнительные strict rules

`DOCxxx` selectors являются алиасами соответствующих `SKDxxx` для upstream-совместимости. Исключение — собственное расширение `SKD608`, у которого нет upstream `DOC608`.

## SKD001 — DocstringParseError

**Уровень:** strict-only.  \n**Autofix:** нет.

Докстринг не удалось корректно разобрать в выбранном/обнаруженном стиле; downstream pydoclint-диагностики для этого докстринга подавляются, чтобы не создавать каскад ложных ошибок.

## SKD002 — PythonSyntaxError

**Уровень:** normal.  \n**Autofix:** нет.

Python source подтверждён как синтаксически невалидный. Диагностика совместима с DOC002 и выдаётся на первой строке файла; infrastructure failure внешнего syntax oracle не считается syntax error и вместо этого получает `SK903`. Для `invalid non-printable character` выполняется upstream-compatible retry после удаления известных invisible Unicode characters.

## SKD003 — DocstringStyleMismatch

**Уровень:** strict-only.  \n**Autofix:** нет.

При включённом `check-style-mismatch` обнаруженный стиль докстринга отличается от configured pydoclint style.

## SKD101 — DocstringArgumentsMissing

**Уровень:** strict-only.  \n**Autofix:** условный safe structural fix.

В секции параметров отсутствуют аргументы из сигнатуры. Formatter может создать полностью отсутствующую секцию из AST, но не реконструирует частично авторскую секцию.

## SKD102 — DocstringArgumentsExtra

**Уровень:** strict-only.  \n**Autofix:** нет.

В докстринге задокументированы параметры, которых нет в эффективной сигнатуре.

## SKD103 — DocstringArgumentsMismatch

**Уровень:** strict-only.  \n**Autofix:** нет.

Набор имён параметров докстринга и эффективной сигнатуры различается.

## SKD104 — DocstringArgumentOrder

**Уровень:** strict-only.  \n**Autofix:** условный lossless fix для Google/NumPy.

Параметры описаны не в порядке эффективной сигнатуры. Formatter переставляет исходные item-блоки целиком только при однозначном 1:1 соответствии; Sphinx автоматически не переставляется.

## SKD105 — DocstringArgumentTypeMismatch

**Уровень:** strict-only.  \n**Autofix:** условный safe type-rewrite для Google/NumPy/Sphinx.

Тип параметра в докстринге не соответствует аннотации сигнатуры с учётом нормализации pydoclint.

## SKD106 — SignatureArgumentTypesMissingAll

**Уровень:** strict-only.  \n**Autofix:** нет.

Конфигурация требует type hints в сигнатуре, но они отсутствуют у всех проверяемых аргументов.

## SKD107 — SignatureArgumentTypesMissingSome

**Уровень:** strict-only.  \n**Autofix:** нет.

Конфигурация требует type hints в сигнатуре, но они отсутствуют у части аргументов.

## SKD108 — SignatureArgumentTypesForbidden

**Уровень:** strict-only.  \n**Autofix:** нет.

Конфигурация запрещает type hints в сигнатуре, но они присутствуют.

## SKD109 — DocstringArgumentTypesMissingAll

**Уровень:** strict-only.  \n**Autofix:** условный safe type-rewrite для Google/NumPy/Sphinx.

Конфигурация требует типы параметров в докстринге, но они отсутствуют у всех параметров.

## SKD110 — DocstringArgumentTypesMissingSome

**Уровень:** strict-only.  \n**Autofix:** условный safe type-rewrite для Google/NumPy/Sphinx.

Конфигурация требует типы параметров в докстринге, но они отсутствуют у части параметров.

## SKD111 — DocstringArgumentTypesForbidden

**Уровень:** strict-only.  \n**Autofix:** условный safe type-rewrite для Google/NumPy/Sphinx.

Конфигурация запрещает type hints параметров в докстринге, но они присутствуют.

## SKD201 — ReturnSectionMissing

**Уровень:** strict-only.  \n**Autofix:** условный safe structural fix.

Функция возвращает значение, но секция `Returns` отсутствует. Formatter создаёт её только когда return type можно безопасно вывести из AST.

## SKD202 — ReturnSectionUnnecessary

**Уровень:** strict-only.  \n**Autofix:** нет.

В докстринге есть `Returns`, хотя функция не имеет документируемого return.

## SKD203 — ReturnTypeMismatch

**Уровень:** strict-only.  \n**Autofix:** условный safe type-rewrite для Google/NumPy/Sphinx.

Тип в `Returns` не соответствует return annotation.

## SKD301 — InitDocstringForbidden

**Уровень:** opt-in.  \n**Autofix:** нет.

Отдельный docstring у `__init__` запрещён. В SKLint это правило намеренно выключено по умолчанию даже в strict-mode и активируется только явным `select` (`DOC301`/`SKD301` или явный prefix selector).

## SKD302 — ClassReturnSectionForbidden

**Уровень:** strict-only.  \n**Autofix:** нет.

Class docstring не должен содержать `Returns` для конструктора.

## SKD303 — InitReturnSectionForbidden

**Уровень:** strict-only.  \n**Autofix:** нет.

Docstring `__init__` не должен содержать `Returns`.

## SKD304 — ClassArgumentSectionForbidden

**Уровень:** strict-only.  \n**Autofix:** нет.

Когда документацией аргументов владеет `__init__`, секция аргументов class docstring запрещена.

## SKD305 — ClassRaisesSectionForbidden

**Уровень:** strict-only.  \n**Autofix:** нет.

Когда документацией исключений владеет `__init__`, `Raises` в class docstring запрещён.

## SKD306 — ClassYieldSectionForbidden

**Уровень:** strict-only.  \n**Autofix:** нет.

Class docstring не должен содержать `Yields` для конструктора.

## SKD307 — InitYieldSectionForbidden

**Уровень:** strict-only.  \n**Autofix:** нет.

Docstring `__init__` не должен содержать `Yields`.

## SKD402 — YieldSectionMissing

**Уровень:** strict-only.  \n**Autofix:** условный safe structural fix.

Generator содержит `yield`, но секция `Yields` отсутствует. Formatter создаёт её только когда yield type можно вывести из annotation/AST.

## SKD403 — YieldSectionUnnecessary

**Уровень:** strict-only.  \n**Autofix:** нет.

В докстринге есть `Yields`, хотя функция не является документируемым generator.

## SKD404 — YieldTypeMismatch

**Уровень:** strict-only.  \n**Autofix:** условный safe type-rewrite для Google/NumPy/Sphinx.

Тип в `Yields` не соответствует generator annotation.

## SKD405 — GeneratorReturnAnnotationMismatch

**Уровень:** strict-only.  \n**Autofix:** нет.

Функция одновременно возвращает значение и yield-ит, но annotation не соответствует Generator-подобной семантике.

## SKD501 — RaisesSectionMissing

**Уровень:** strict-only.  \n**Autofix:** условный safe structural fix.

Функция явно поднимает исключения, но `Raises` отсутствует. Formatter может создать полностью отсутствующую секцию из известных AST exception names.

## SKD502 — RaisesSectionUnnecessary

**Уровень:** strict-only.  \n**Autofix:** нет.

Докстринг объявляет исключения, для которых SKLint не видит runtime exception path. Анализ учитывает явные `raise`/`assert` и распространённые implicit paths вроде division/modulo/indexing.

Полный interprocedural exception-flow через произвольные callees пока не строится. Для wrapper-heavy проектов можно явно включить `[tool.sklint] allow_documented_propagated_exceptions = true`: тогда наличие call expression считается допустимым основанием для документированного propagated `Raises:` без ложного SKD502. По умолчанию опция выключена, чтобы сохранить строгую pydoclint-compatible семантику. Pure signature stubs с `...` не проверяются по direct-body `Raises` logic: документация исключений описывает отсутствующую реализацию, а не ellipsis-body.

## SKD503 — RaisedExceptionsMismatch

**Уровень:** strict-only.  \n**Autofix:** нет.

Набор документированных исключений не совпадает с реально поднимаемыми; дубликаты также считаются ошибкой. Для variable re-raise SKLint выводит тип из annotations параметров/локальных переменных, `self.attr` и атрибутов локально созданного typed object (`capture = Capture(); raise capture.error`), убирая `None` из Optional/union annotation.

## SKD504 — AssertRaisesSectionMissing

**Уровень:** strict-only.  \n**Autofix:** условный safe structural fix.

При включённой соответствующей опции `assert` требует `AssertionError` в `Raises`; полностью отсутствующую секцию formatter может создать.

## SKD601 — ClassAttributesMissing

**Уровень:** strict-only.  \n**Autofix:** условный safe structural fix.

В class docstring отсутствуют эффективные class/dataclass/PEP 681 attributes. Formatter может создать полностью отсутствующую секцию из модели полей.

## SKD602 — ClassAttributesExtra

**Уровень:** strict-only.  \n**Autofix:** нет.

В class docstring задокументированы атрибуты, которых нет в effective field model.

## SKD603 — ClassAttributesMismatch

**Уровень:** strict-only.  \n**Autofix:** нет.

Набор документированных class attributes отличается от effective field model.

## SKD604 — ClassAttributeOrder

**Уровень:** strict-only.  \n**Autofix:** условный lossless fix для Google/NumPy.

Порядок class attributes отличается от effective field order, включая наследуемые dataclass/PEP 681 fields. Formatter переставляет оригинальные блоки только при однозначном соответствии.

## SKD605 — ClassAttributeTypeMismatch

**Уровень:** strict-only.  \n**Autofix:** условный safe type-rewrite для Google/NumPy/Sphinx.

Тип class attribute в докстринге отличается от аннотации/эффективного default-aware field type. Для `ctypes.Structure`/`Union` явная Python annotation имеет приоритет над raw `_fields_` storage declaration. `POINTER(T)` нормализуется для сравнения как `POINTER[T]`; неоднозначный storage-only ctypes mismatch не получает safe docstring rewrite.

## SKD606 — InlineClassAttributeDocForbidden

**Уровень:** strict-only.  \n**Autofix:** нет.

Inline-документация class attribute запрещена, когда configured policy требует class docstring section.

## SKD607 — ClassAttributesSectionForbidden

**Уровень:** strict-only.  \n**Autofix:** нет.

`Attributes` section запрещена, когда configured policy требует inline class-variable docs.

## SKD608 — DocstringArgumentDescriptionEmpty

**Уровень:** strict-only.  \n**Autofix:** нет.

Каждый документированный параметр/аргумент обязан иметь непустое описание. Поддерживаются Google, NumPy и Sphinx, включая multiline descriptions.

## SK901 — MagicNumericConstant

Числа внутри выражения, присваиваемого явно именованной константе (`UPPER_CASE` или аннотация `Final`), считаются самодокументируемым контекстом и не требуют дополнительного `SK901`-подавления.

Непосредственный numeric/signed-numeric literal именованного keyword argument тоже считается самодокументируемым: `connect(timeout=0.2)` проходит без SK901. Исключение относится только к самому direct literal: в `connect(timeout=BASE_TIMEOUT * 2)` коэффициент `2` продолжает анализироваться, как и positional `connect(0.2)`.

Expected literals внутри Python `assert`, стандартных assertion-методов `unittest`/`unittest.mock` и project-configured assertion helpers считаются test oracle, а не runtime magic values. Дополнительные helper names/patterns задаются через `[tool.sklint].assertion_helpers`, например `['verify', 'verify_*', 'assert_*']`; `*` поддерживается и для qualified calls. Для method-style assertion terminal callable (`assert_called_with`, `assert_called_once_with` и т.п.) распознаётся независимо от формы receiver: обычный `Name`, `Attribute`, `Subscript`, `Call` и parenthesized receiver имеют одинаковую oracle-семантику. Oracle-expression policy разрешает direct expected literals, expected-data containers и арифметику, непосредственно описывающую ожидаемое значение, но прекращает oracle-exemption при входе в обычный вложенный runtime `Call`: его positional/keyword arguments снова анализируются как control/tuning call context. Это не отключает SK901 по пути `tests/**`.

Для намеренных многострочных test/data vectors явный `# noqa: SK901` (или эквивалентный local `sklint: ignore SK901`) на первой либо закрывающей строке многострочного simple statement действует на `SK901` внутри только этого statement. На средней continuation-строке suppression остаётся line-local; compound statement headers не расширяют scope на тело.

**Уровень:** strict-only.  \n**Autofix:** нет.

Запрещает неочевидные числовые константы по объединённой семантике Ruff PLR2004 и WPS432. Разрешены self-documenting literal contexts/common values и специальные `sys.version*` comparisons; всё тело точного `if __name__ == "__main__":` исключено.



## SK902 — PartialAstAnalysis

**Уровень:** normal.  \n**Autofix:** нет.

Python-файл синтаксически валиден для доступного изолированного CPython, но embedded parser SKLint не смог построить полный AST даже после compatibility rewrite. Такой файл не считается полностью проанализированным: diagnostic предотвращает silent false-green для AST-dependent rules. Compatibility layer покрывает используемые StableKite формы PEP 701/695/696, включая nested/multiline f-strings, generic classes/functions и default type parameters; SK902 остаётся safety net для будущих grammar gaps.

## SK903 — SyntaxOracleUnavailable

**Уровень:** normal.  \n**Autofix:** нет.

Embedded parser не смог разобрать файл, а внешний изолированный syntax oracle (`SKLINT_PYTHON`, `python3`, `python` или `py -3`) отсутствует, завершился инфраструктурной ошибкой либо превысил timeout. Это состояние не трактуется как syntax error исходника: `SKD002` выдаётся только после подтверждённого syntax rejection.
