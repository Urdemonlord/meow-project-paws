import { useCallback, useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { DashboardLayout } from "@/components/layout/DashboardLayout";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar";
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogTrigger } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { supabase } from "@/integrations/supabase/client";
import { useToast } from "@/hooks/use-toast";
import { ArrowLeft, Calendar, User, Plus, Trash2 } from "lucide-react";
import ProjectChat from "@/components/project/ProjectChat";
import TeamManagement from "@/components/project/TeamManagement";
import ProjectTimeline from "@/components/project/ProjectTimeline";
import ProjectNotes from "@/components/project/ProjectNotes";
import ProjectAssets from "@/components/project/ProjectAssets";
import ProjectTaskAssignments from "@/components/project/ProjectTaskAssignments";
import { getErrorMessage } from "@/lib/utils";

interface Project {
  id: string;
  name: string;
  description: string | null;
  status: string;
  deadline: string | null;
  start_date: string | null;
  client_name: string | null;
  created_at: string;
  created_by: string;
}

interface Task {
  id: string;
  title: string;
  status: string;
  priority: string;
  deadline: string | null;
  assigned_to: string | null;
  profiles?: {
    id: string;
    full_name: string | null;
    username: string | null;
    avatar_url: string | null;
  } | null;
}

const ProjectDetail = () => {
  const { id } = useParams();
  const navigate = useNavigate();
  const { toast } = useToast();
  const [project, setProject] = useState<Project | null>(null);
  const [tasks, setTasks] = useState<Task[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [currentUserId, setCurrentUserId] = useState<string | null>(null);
  const [isTaskDialogOpen, setIsTaskDialogOpen] = useState(false);
  const [taskFormData, setTaskFormData] = useState({
    title: "",
    description: "",
    priority: "medium",
    status: "todo",
    deadline: "",
  });

  const getCurrentUser = useCallback(async () => {
    const { data: { user } } = await supabase.auth.getUser();
    setCurrentUserId(user?.id || null);
  }, []);

  const fetchProjectDetails = useCallback(async () => {
    try {
      const { data, error } = await supabase
        .from("projects")
        .select("*")
        .eq("id", id)
        .maybeSingle();

      if (error) throw error;
      if (!data) throw new Error("Project not found");
      setProject(data);
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
      navigate("/projects");
    } finally {
      setIsLoading(false);
    }
  }, [id, navigate, toast]);

  const fetchProjectTasks = useCallback(async () => {
    try {
      const { data, error } = await supabase
        .from("tasks")
        .select(`
          id, 
          title, 
          status, 
          priority, 
          deadline,
          assigned_to
        `)
        .eq("project_id", id)
        .order("created_at", { ascending: false });

      if (error) throw error;
      
      // Fetch profiles for assigned users
      const tasksWithProfiles = await Promise.all(
        (data || []).map(async (task) => {
          if (task.assigned_to) {
            const { data: profile } = await supabase
              .from("profiles")
              .select("id, full_name, username, avatar_url")
              .eq("id", task.assigned_to)
              .single();
            
            return { ...task, profiles: profile };
          }
          return { ...task, profiles: null };
        })
      );
      
      setTasks(tasksWithProfiles);
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    }
  }, [id, toast]);

  const handleCreateTask = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      const { data: { user } } = await supabase.auth.getUser();
      if (!user) throw new Error("No user found");

      const { error } = await supabase
        .from("tasks")
        .insert({
          project_id: id,
          title: taskFormData.title,
          description: taskFormData.description || null,
          priority: taskFormData.priority,
          status: taskFormData.status,
          deadline: taskFormData.deadline || null,
          created_by: user.id,
        });

      if (error) throw error;

      toast({
        title: "Success",
        description: "Task created successfully",
      });

      setIsTaskDialogOpen(false);
      setTaskFormData({
        title: "",
        description: "",
        priority: "medium",
        status: "todo",
        deadline: "",
      });
      
      void fetchProjectTasks();
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    }
  };

  const handleDeleteTask = async (taskId: string, taskTitle: string) => {
    if (!confirm(`Are you sure you want to delete task "${taskTitle}"?`)) {
      return;
    }

    try {
      const { error } = await supabase
        .from("tasks")
        .delete()
        .eq("id", taskId);

      if (error) throw error;

      toast({
        title: "Success",
        description: "Task deleted successfully",
      });
      
      void fetchProjectTasks();
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    }
  };

  useEffect(() => {
    if (id) {
      void fetchProjectDetails();
      void fetchProjectTasks();
      void getCurrentUser();
    }
  }, [fetchProjectDetails, fetchProjectTasks, getCurrentUser, id]);

  const getPriorityColor = (priority: string) => {
    switch (priority) {
      case "high":
        return "destructive";
      case "medium":
        return "default";
      default:
        return "secondary";
    }
  };

  if (isLoading) {
    return (
      <DashboardLayout>
        <div className="flex items-center justify-center py-12">
          <div className="animate-spin rounded-full h-12 w-12 border-b-2 border-primary"></div>
        </div>
      </DashboardLayout>
    );
  }

  if (!project) return null;

  return (
    <DashboardLayout>
      <div className="space-y-4 md:space-y-6">
        <div className="flex items-center gap-2 md:gap-4">
          <Button variant="ghost" size="icon" onClick={() => navigate("/projects")} className="flex-shrink-0">
            <ArrowLeft className="h-5 w-5" />
          </Button>
          <div className="flex-1 min-w-0">
            <h1 className="text-xl md:text-3xl font-bold glow-text truncate">{project.name}</h1>
            <p className="text-xs md:text-sm text-muted-foreground hidden sm:block">Project details and tasks</p>
          </div>
          <Badge variant={project.status === "active" ? "default" : "secondary"} className="flex-shrink-0">
            {project.status}
          </Badge>
        </div>

        <div className="grid gap-4 md:gap-6 md:grid-cols-2">
          <Card className="glass">
            <CardHeader className="pb-3 md:pb-6">
              <CardTitle className="text-base md:text-lg">Project Information</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3 md:space-y-4 text-sm md:text-base">
              {project.description && (
                <div>
                  <p className="text-xs md:text-sm text-muted-foreground mb-1">Description</p>
                  <p className="text-sm md:text-base">{project.description}</p>
                </div>
              )}
              {project.client_name && (
                <div className="flex items-center gap-2">
                  <User className="h-3 w-3 md:h-4 md:w-4 text-muted-foreground flex-shrink-0" />
                  <span className="text-xs md:text-sm text-muted-foreground">Client:</span>
                  <span className="text-sm md:text-base truncate">{project.client_name}</span>
                </div>
              )}
              {project.deadline && (
                <div className="flex items-center gap-2">
                  <Calendar className="h-3 w-3 md:h-4 md:w-4 text-muted-foreground flex-shrink-0" />
                  <span className="text-xs md:text-sm text-muted-foreground">Deadline:</span>
                  <span className="text-sm md:text-base">{new Date(project.deadline).toLocaleDateString()}</span>
                </div>
              )}
              <div className="text-sm md:text-base">
                <span className="text-xs md:text-sm text-muted-foreground">Created:</span>{" "}
                {new Date(project.created_at).toLocaleDateString()}
              </div>
            </CardContent>
          </Card>

          <Card className="glass">
            <CardHeader className="pb-3 md:pb-6">
              <div className="flex flex-col sm:flex-row sm:items-center gap-2 sm:gap-4">
                <CardTitle className="text-base md:text-lg">Tasks ({tasks.length})</CardTitle>
                <div className="flex gap-2">
                  <Dialog open={isTaskDialogOpen} onOpenChange={setIsTaskDialogOpen}>
                    <DialogTrigger asChild>
                      <Button size="sm" className="gap-1 md:gap-2 text-xs md:text-sm h-8 md:h-9">
                        <Plus className="h-3 w-3 md:h-4 md:w-4" />
                        <span className="hidden sm:inline">Add Task</span>
                        <span className="sm:hidden">Add</span>
                      </Button>
                    </DialogTrigger>
                    <DialogContent className="glass max-w-[95vw] sm:max-w-md max-h-[90vh] overflow-y-auto">
                      <DialogHeader>
                        <DialogTitle className="text-base md:text-lg">Create New Task</DialogTitle>
                      </DialogHeader>
                      <form onSubmit={handleCreateTask} className="space-y-3 md:space-y-4">
                        <div className="space-y-2">
                          <Label htmlFor="title" className="text-sm">Task Title *</Label>
                          <Input
                            id="title"
                            value={taskFormData.title}
                            onChange={(e) => setTaskFormData({ ...taskFormData, title: e.target.value })}
                            placeholder="Enter task title"
                            className="text-sm md:text-base"
                            required
                          />
                        </div>

                        <div className="space-y-2">
                          <Label htmlFor="description" className="text-sm">Description</Label>
                          <Textarea
                            id="description"
                            value={taskFormData.description}
                            onChange={(e) => setTaskFormData({ ...taskFormData, description: e.target.value })}
                            placeholder="Enter task description"
                            className="text-sm md:text-base"
                            rows={3}
                          />
                        </div>

                        <div className="grid grid-cols-2 gap-3 md:gap-4">
                          <div className="space-y-2">
                            <Label htmlFor="priority" className="text-sm">Priority</Label>
                            <Select
                              value={taskFormData.priority}
                              onValueChange={(value) => setTaskFormData({ ...taskFormData, priority: value })}
                            >
                              <SelectTrigger id="priority">
                                <SelectValue />
                              </SelectTrigger>
                              <SelectContent>
                                <SelectItem value="low">Low</SelectItem>
                                <SelectItem value="medium">Medium</SelectItem>
                                <SelectItem value="high">High</SelectItem>
                              </SelectContent>
                            </Select>
                          </div>

                          <div className="space-y-2">
                            <Label htmlFor="status" className="text-sm">Status</Label>
                            <Select
                              value={taskFormData.status}
                              onValueChange={(value) => setTaskFormData({ ...taskFormData, status: value })}
                            >
                              <SelectTrigger id="status" className="text-sm md:text-base">
                                <SelectValue />
                              </SelectTrigger>
                              <SelectContent>
                                <SelectItem value="todo">To Do</SelectItem>
                                <SelectItem value="in_progress">In Progress</SelectItem>
                                <SelectItem value="done">Done</SelectItem>
                              </SelectContent>
                            </Select>
                          </div>
                        </div>

                        <div className="space-y-2">
                          <Label htmlFor="deadline" className="text-sm">Deadline</Label>
                          <Input
                            id="deadline"
                            type="date"
                            value={taskFormData.deadline}
                            onChange={(e) => setTaskFormData({ ...taskFormData, deadline: e.target.value })}
                            className="text-sm md:text-base"
                          />
                        </div>

                        <div className="flex justify-end gap-2">
                          <Button
                            type="button"
                            variant="outline"
                            onClick={() => setIsTaskDialogOpen(false)}
                            className="text-sm md:text-base"
                          >
                            Cancel
                          </Button>
                          <Button type="submit" className="text-sm md:text-base">Create Task</Button>
                        </div>
                      </form>
                    </DialogContent>
                  </Dialog>
                  {tasks.length > 0 && (
                    <Button
                      variant="outline"
                      size="sm"
                      className="text-xs md:text-sm h-8 md:h-9"
                      onClick={() =>
                        document
                          .getElementById("task-assignments")
                          ?.scrollIntoView({ behavior: "smooth", block: "start" })
                      }
                    >
                      <span className="hidden sm:inline">Kelola Penugasan</span>
                      <span className="sm:hidden">Assign</span>
                    </Button>
                  )}
                </div>
              </div>
            </CardHeader>
            <CardContent className="space-y-2 md:space-y-3">
              {tasks.length === 0 ? (
                <p className="text-center text-xs md:text-sm text-muted-foreground py-6 md:py-8">
                  No tasks yet for this project
                </p>
              ) : (
                tasks.slice(0, 5).map((task) => (
                  <div
                    key={task.id}
                    className="flex items-start gap-2 md:gap-3 p-2 md:p-3 rounded-lg bg-card/50 hover:bg-card/70 transition-colors group"
                  >
                    <div className="flex-1 min-w-0">
                      <p className="text-sm md:text-base font-medium truncate">{task.title}</p>
                      <div className="flex flex-wrap items-center gap-1.5 md:gap-2 mt-1">
                        {task.deadline && (
                          <p className="text-[10px] md:text-xs text-muted-foreground whitespace-nowrap">
                            Due: {new Date(task.deadline).toLocaleDateString()}
                          </p>
                        )}
                        {task.profiles && (
                          <>
                            {task.deadline && <span className="text-[10px] md:text-xs text-muted-foreground">•</span>}
                            <div className="flex items-center gap-1">
                              <Avatar className="h-4 w-4 md:h-5 md:w-5">
                                <AvatarImage src={task.profiles.avatar_url || ""} />
                                <AvatarFallback className="text-[8px] md:text-[10px]">
                                  {task.profiles.full_name?.charAt(0) || task.profiles.username?.charAt(0) || "?"}
                                </AvatarFallback>
                              </Avatar>
                              <span className="text-[10px] md:text-xs text-muted-foreground truncate max-w-[100px] md:max-w-none">
                                {task.profiles.full_name || task.profiles.username || "Unknown"}
                              </span>
                            </div>
                          </>
                        )}
                      </div>
                    </div>
                    <div className="flex items-center gap-1.5 md:gap-2 flex-shrink-0">
                      <Badge variant={getPriorityColor(task.priority)} className="text-[10px] md:text-xs px-1.5 md:px-2 py-0.5">
                        {task.priority}
                      </Badge>
                      <Button
                        variant="ghost"
                        size="icon"
                        className="h-7 w-7 md:h-8 md:w-8 md:opacity-0 md:group-hover:opacity-100 transition-opacity"
                        onClick={() => handleDeleteTask(task.id, task.title)}
                      >
                        <Trash2 className="h-3 w-3 md:h-4 md:w-4 text-destructive" />
                      </Button>
                    </div>
                  </div>
                ))
              )}
            </CardContent>
          </Card>
        </div>

        <div className="grid gap-4 md:gap-6 lg:grid-cols-2 mt-4 md:mt-6">
          <TeamManagement
            projectId={id!}
            isCreator={project.created_by === currentUserId}
          />
          <ProjectTimeline
            projectId={id!}
            startDate={project.start_date}
            deadline={project.deadline}
            isCreator={project.created_by === currentUserId}
            onUpdate={fetchProjectDetails}
          />
        </div>
        <div className="mt-4 md:mt-6" id="task-assignments">
          <ProjectTaskAssignments
            projectId={id!}
            onAssignmentsChange={fetchProjectTasks}
          />
        </div>

        <div className="grid gap-4 md:gap-6 lg:grid-cols-2 mt-4 md:mt-6">
          <ProjectNotes projectId={id!} />
          <ProjectAssets projectId={id!} />
        </div>

        <div className="mt-4 md:mt-6">
          <ProjectChat projectId={id!} />
        </div>
      </div>
    </DashboardLayout>
  );
};

export default ProjectDetail;
