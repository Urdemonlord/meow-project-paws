import { useCallback, useEffect, useRef, useState } from "react";
import { supabase } from "@/integrations/supabase/client";
import { useToast } from "@/hooks/use-toast";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Send } from "lucide-react";
import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar";
import { formatDistanceToNow } from "date-fns";
import { getErrorMessage } from "@/lib/utils";

interface MessageProfile {
  full_name: string | null;
  email: string;
  avatar_url: string | null;
}

interface Message {
  id: string;
  content: string;
  created_at: string;
  user_id: string;
  profiles?: MessageProfile;
}

interface ProjectChatProps {
  projectId: string;
}

const ProjectChat = ({ projectId }: ProjectChatProps) => {
  const { toast } = useToast();
  const [messages, setMessages] = useState<Message[]>([]);
  const [newMessage, setNewMessage] = useState("");
  const [isLoading, setIsLoading] = useState(true);
  const [currentUserId, setCurrentUserId] = useState<string | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);

  const getCurrentUser = useCallback(async () => {
    const { data: { user } } = await supabase.auth.getUser();
    setCurrentUserId(user?.id || null);
  }, []);

  const scrollToBottom = () => {
    if (scrollRef.current) {
      scrollRef.current.scrollIntoView({ behavior: "smooth" });
    }
  };

  const fetchMessages = useCallback(async () => {
    try {
      const { data, error } = await supabase
        .from("project_messages")
        .select("*")
        .eq("project_id", projectId)
        .order("created_at", { ascending: true });

      if (error) throw error;

      // Fetch profiles separately
      if (data && data.length > 0) {
        const userIds = [...new Set(data.map((m) => m.user_id))];
        const { data: profilesData } = await supabase
          .from("profiles")
          .select("id, full_name, email, avatar_url")
          .in("id", userIds);

        const profilesMap = new Map<string, MessageProfile>(
          (profilesData || []).map((p) => [
            p.id,
            {
              full_name: p.full_name,
              email: p.email,
              avatar_url: p.avatar_url,
            },
          ])
        );

        const fallbackProfile: MessageProfile = {
          full_name: null,
          email: "Unknown",
          avatar_url: null,
        };

        const messagesWithProfiles = data.map((msg) => ({
          ...msg,
          profiles: profilesMap.get(msg.user_id) || fallbackProfile,
        }));
        setMessages(messagesWithProfiles);
      } else {
        setMessages([]);
      }

      setTimeout(scrollToBottom, 100);
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    } finally {
      setIsLoading(false);
    }
  }, [projectId, toast]);

  useEffect(() => {
    void fetchMessages();
    void getCurrentUser();

    const channel = supabase
      .channel("project-messages")
      .on(
        "postgres_changes",
        {
          event: "INSERT",
          schema: "public",
          table: "project_messages",
          filter: `project_id=eq.${projectId}`,
        },
        async (payload) => {
          const newMessage = payload.new as Message;
          const { data: profileData } = await supabase
            .from("profiles")
            .select("full_name, email, avatar_url")
            .eq("id", newMessage.user_id)
            .maybeSingle();

          const fallbackProfile: MessageProfile = {
            full_name: null,
            email: "Unknown",
            avatar_url: null,
          };

          setMessages((prev) => [
            ...prev,
            {
              ...newMessage,
              profiles: profileData
                ? {
                    full_name: profileData.full_name,
                    email: profileData.email,
                    avatar_url: profileData.avatar_url,
                  }
                : fallbackProfile,
            },
          ]);
          scrollToBottom();
        }
      )
      .subscribe();

    return () => {
      supabase.removeChannel(channel);
    };
  }, [fetchMessages, getCurrentUser, projectId]);

  const handleSendMessage = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!newMessage.trim()) return;

    try {
      const { data: { user } } = await supabase.auth.getUser();
      if (!user) throw new Error("Not authenticated");

      const { error } = await supabase.from("project_messages").insert({
        project_id: projectId,
        user_id: user.id,
        content: newMessage.trim(),
      });

      if (error) throw error;

      setNewMessage("");
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    }
  };

  const getInitials = (name: string | null, email: string) => {
    if (name) {
      return name.split(" ").map(n => n[0]).join("").toUpperCase().slice(0, 2);
    }
    return email[0].toUpperCase();
  };

  return (
    <Card className="glass h-[500px] md:h-[600px] flex flex-col">
      <CardHeader className="pb-3">
        <CardTitle className="flex items-center gap-2 text-lg">
          💬 Project Chat
        </CardTitle>
      </CardHeader>
      <CardContent className="flex-1 flex flex-col p-0 overflow-hidden">
        <ScrollArea className="flex-1 px-3 md:px-4">
          {isLoading ? (
            <div className="flex items-center justify-center py-8">
              <div className="animate-spin rounded-full h-8 w-8 border-b-2 border-primary"></div>
            </div>
          ) : messages.length === 0 ? (
            <div className="flex flex-col items-center justify-center py-8 px-4 text-center">
              <div className="text-4xl mb-2">💬</div>
              <p className="text-sm text-muted-foreground">
                No messages yet. Start the conversation!
              </p>
            </div>
          ) : (
            <div className="space-y-4 py-4">
              {messages.map((message) => {
                const isOwnMessage = message.user_id === currentUserId;
                return (
                  <div
                    key={message.id}
                    className={`flex gap-2 md:gap-3 items-end ${isOwnMessage ? "flex-row-reverse" : ""}`}
                  >
                    <Avatar className="h-8 w-8 md:h-10 md:w-10 flex-shrink-0">
                      <AvatarImage
                        src={message.profiles?.avatar_url || undefined}
                        alt={
                          message.profiles?.full_name ||
                          message.profiles?.email ||
                          "User avatar"
                        }
                      />
                      <AvatarFallback className="bg-primary/20 text-primary text-xs">
                        {getInitials(
                          message.profiles?.full_name || null,
                          message.profiles?.email || ""
                        )}
                      </AvatarFallback>
                    </Avatar>
                    <div className={`flex flex-col max-w-[75%] md:max-w-[70%] ${isOwnMessage ? "items-end" : "items-start"}`}>
                      <div className={`flex items-center gap-2 mb-1 px-1 ${isOwnMessage ? "flex-row-reverse" : ""}`}>
                        <span className="text-xs md:text-sm font-medium truncate">
                          {isOwnMessage ? "You" : (message.profiles?.full_name || message.profiles?.email)}
                        </span>
                        <span className="text-[10px] md:text-xs text-muted-foreground whitespace-nowrap">
                          {formatDistanceToNow(new Date(message.created_at), {
                            addSuffix: true,
                          })}
                        </span>
                      </div>
                      <div
                        className={`rounded-2xl px-3 md:px-4 py-2 md:py-2.5 text-sm md:text-base break-words ${
                          isOwnMessage
                            ? "bg-primary text-primary-foreground rounded-br-sm"
                            : "bg-muted rounded-bl-sm"
                        }`}
                      >
                        {message.content}
                      </div>
                    </div>
                  </div>
                );
              })}
              <div ref={scrollRef} />
            </div>
          )}
        </ScrollArea>

        <form onSubmit={handleSendMessage} className="p-3 md:p-4 border-t bg-card/50">
          <div className="flex gap-2">
            <Input
              value={newMessage}
              onChange={(e) => setNewMessage(e.target.value)}
              placeholder="Type a message..."
              className="flex-1 text-sm md:text-base"
              disabled={isLoading}
            />
            <Button 
              type="submit" 
              size="icon" 
              disabled={!newMessage.trim() || isLoading}
              className="flex-shrink-0"
            >
              <Send className="h-4 w-4" />
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
};

export default ProjectChat;
