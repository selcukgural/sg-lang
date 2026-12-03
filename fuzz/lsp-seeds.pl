#!/usr/bin/env perl
# The first corpus of the target `lsp` (choice 2678), written by `run.sh` when the corpus is empty:
#   perl lsp-seeds.pl <folder of the corpus> <file.sg>...
# For each program, a session of an editor, a message a line after the odd byte that says so: it
# starts the server, opens the program, asks what an editor asks of a file, changes it, closes it
# and ends the server. Perl, since the image has it and no other tool that writes JSON.
use strict;
use warnings;

my ($corpus, @files) = @ARGV;
my $uri = 'file:///sg-fuzz-nowhere/fuzz.sg';
my $doc = qq({"uri":"$uri"});
my $at = qq("position":{"line":1,"character":4});
my $range = qq("range":{"start":{"line":0,"character":0},"end":{"line":3,"character":0}});

sub quoted {
    my ($text) = @_;
    $text =~ s/\\/\\\\/g;
    $text =~ s/"/\\"/g;
    $text =~ s/\n/\\n/g;
    $text =~ s/\r/\\r/g;
    $text =~ s/\t/\\t/g;
    $text =~ s/([\x00-\x1f])/sprintf("\\u%04x", ord($1))/ge;
    return qq("$text");
}

my $n = 0;
for my $file (@files) {
    open(my $in, '<:raw', $file) or next;
    local $/;
    my $text = <$in>;
    close($in);
    my $id = 0;
    my $ask = sub { my ($method, $params) = @_; $id++; return qq({"jsonrpc":"2.0","id":$id,"method":"$method","params":$params}) };
    my $tell = sub { my ($method, $params) = @_; return qq({"jsonrpc":"2.0","method":"$method","params":$params}) };
    my @messages = (
        $ask->('initialize', '{"capabilities":{"textDocument":{"codeAction":{"resolveSupport":{"properties":["edit"]}},"signatureHelp":{"signatureInformation":{"parameterInformation":{"labelOffsetSupport":true}}},"foldingRange":{"rangeLimit":100}},"workspace":{"codeLens":{"refreshSupport":true}}}}'),
        $tell->('initialized', '{}'),
        $tell->('textDocument/didOpen', qq({"textDocument":{"uri":"$uri","languageId":"sg","version":1,"text":) . quoted($text) . '}}'),
        $ask->('textDocument/documentSymbol', qq({"textDocument":$doc})),
        $ask->('textDocument/foldingRange', qq({"textDocument":$doc})),
        $ask->('textDocument/formatting', qq({"textDocument":$doc,"options":{"tabSize":4,"insertSpaces":true}})),
        $ask->('textDocument/semanticTokens/full', qq({"textDocument":$doc})),
        $ask->('textDocument/hover', qq({"textDocument":$doc,$at})),
        $ask->('textDocument/completion', qq({"textDocument":$doc,$at})),
        $ask->('textDocument/definition', qq({"textDocument":$doc,$at})),
        $ask->('textDocument/references', qq({"textDocument":$doc,$at,"context":{"includeDeclaration":true}})),
        $ask->('textDocument/prepareRename', qq({"textDocument":$doc,$at})),
        $ask->('textDocument/rename', qq({"textDocument":$doc,$at,"newName":"renamed"})),
        $ask->('textDocument/signatureHelp', qq({"textDocument":$doc,$at})),
        $ask->('textDocument/codeAction', qq({"textDocument":$doc,$range,"context":{"diagnostics":[]}})),
        $ask->('textDocument/inlayHint', qq({"textDocument":$doc,$range})),
        $ask->('textDocument/codeLens', qq({"textDocument":$doc})),
        $ask->('textDocument/prepareCallHierarchy', qq({"textDocument":$doc,$at})),
        $ask->('workspace/symbol', '{"query":"ma"}'),
        $tell->('textDocument/didChange', qq({"textDocument":{"uri":"$uri","version":2},"contentChanges":[{"text":) . quoted("$text\n// changed\n") . '}]}'),
        $tell->('textDocument/didClose', qq({"textDocument":$doc})),
        $ask->('shutdown', 'null'),
        $tell->('exit', 'null'),
    );
    $n++;
    open(my $out, '>:raw', "$corpus/seed-$n") or die "$corpus/seed-$n: $!";
    print $out "\x01", join("\n", @messages);
    close($out);
}
